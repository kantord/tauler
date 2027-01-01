//! Turning a layout tree into pixels, and not doing it twice.
//!
//! Rasterization is the whole cost of a tick: 40–90ms for a full-height panel at
//! 365×2160, against under a millisecond for everything upstream of it — JSX evaluation,
//! layout parsing, the cache lookup. That is why none of it happens on the tick thread:
//! [`worker`] owns the one thread that draws, and [`cache`] the frames it has drawn
//! already (ADR 0023). The functions here draw unconditionally — the decision not to is
//! the cache's, and the cache is the worker's.
//!
//! What stays global is the context a render needs and a hit-test also reads: fonts and
//! decoded images. It sits behind an `Arc` a render snapshots rather than a lock a render
//! holds, so measuring where a click landed does not wait out a 90ms draw. The backdrop
//! is bound into each render's own copy of the image map, so there is no shared slot for
//! one surface's slice of wallpaper to be read out of by another.
//!
//! Rendering is software only (takumi + tiny-skia), which is why this module is one of
//! the two a second display backend did not have to touch (ADR 0010).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use takumi::prelude::{
    Cache, CacheOptions, Error, FontResource, FontSource, Fonts, GenericFamily, ImageCacheMode,
    ImageSource, Node, RenderOptions, SvgOptions, Viewport,
};
use takumi::{render, render_svg};

pub mod cache;
mod embedded;
pub mod measure;
pub mod picture;
pub mod worker;

use crate::backdrop::{Backdrop, ROOT_BG_KEY};
use crate::config::{ExtraFont, FontConfig};
use crate::layout::parse_layout;

/// Everything a render needs that outlives a single frame.
///
/// takumi has no global context of its own: fonts live in a [`Fonts`] handle and
/// decoded images are handed to each render individually, so tauler owns both and
/// passes them down per frame.
#[derive(Clone)]
pub struct RenderContext {
    pub fonts: Fonts,
    /// Pre-decoded images keyed by the `src` a node references them by.
    pub images: HashMap<Arc<str>, ImageSource>,
    /// The failure last reported for each `src` that did not load.
    pub image_failures: HashMap<Arc<str>, ImageFailure>,
    /// What takumi keeps across renders: decoded images and SVG rasters, glyphs and
    /// masks, parsed stylesheets and classes, all in one pool of [`CACHE_MAX_BYTES`].
    /// Clones share one store, so the copy-on-write of a reload keeps what was
    /// already decoded. Every render is handed this one; a render without a cache
    /// falls back to takumi's own process-wide pool, a second budget.
    pub cache: Cache,
    /// The cache a Picture's SVG is drawn with ([`picture`]): glyphs and masks, no
    /// images. Each redraw of a D3Figure is a different SVG that nothing asks for
    /// again — the bitmap drawn from it is what [`picture`] keeps, until the
    /// figure is replaced — so keeping the decoded SVG would only fill the cache
    /// with what a live chart left behind.
    pub picture_cache: Cache,
    /// What `measureText` has measured with these fonts ([`measure`]).
    pub text_metrics: measure::Cache,
}

/// Why an image did not load, and the file it did not load from.
#[derive(Clone)]
pub struct ImageFailure {
    reason: String,
    /// `None` if the file could not be read: a missing one is tried again once it
    /// appears, any other on the next tick.
    file: Option<FileStamp>,
}

/// Tells one state of a file from another. By ctime rather than mtime, which a chmod
/// or a replacement that preserves it leaves alone.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    ctime: i64,
    ctime_nsec: i64,
    len: u64,
}

impl FileStamp {
    /// `None` if there is no file at `path` to stat.
    fn of(path: &str) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let file = std::fs::metadata(path).ok()?;
        Some(Self {
            ctime: file.ctime(),
            ctime_nsec: file.ctime_nsec(),
            len: file.len(),
        })
    }
}

/// Behind an `Arc` so a render can take a snapshot and let go of the lock: the
/// render worker and the tick thread rasterize concurrently, and a lock held for
/// the length of a render would put one back in the other's way. Mutation is
/// copy-on-write ([`Arc::make_mut`]), so a reload cannot pull the context out
/// from under a render already using it.
/// The bytes the render cache may hold. A ceiling, not an allocation: the pool grows
/// as entries are kept and evicts past this.
///
/// A layout with a live chart reaches it: every redraw of a D3Figure is a new SVG,
/// which takumi keeps although nothing asks for it again. Measured on a layout
/// with two charts redrawn every second, those grew by 6.6 MiB a minute and glyphs
/// held 0.1 MiB, so the size bounds what the charts leave behind, not what a frame
/// needs.
///
/// It does not decide which masks are kept. takumi reuses a rounded box's mask only
/// when it is at most 256 KiB, whatever this is set to, so a box larger than that —
/// a full-height workspace frame — is rasterized again on every render.
const CACHE_MAX_BYTES: u64 = 64 << 20;

/// The bytes [`RenderContext::picture_cache`] may hold: the glyphs of chart labels.
const PICTURE_CACHE_MAX_BYTES: u64 = 8 << 20;

impl Default for RenderContext {
    fn default() -> Self {
        Self {
            fonts: Fonts::default(),
            images: HashMap::new(),
            image_failures: HashMap::new(),
            cache: CacheOptions::builder().max_bytes(CACHE_MAX_BYTES).build(),
            picture_cache: CacheOptions::builder()
                .max_bytes(PICTURE_CACHE_MAX_BYTES)
                .images(ImageCacheMode::None)
                .build(),
            text_metrics: measure::Cache::default(),
        }
    }
}

static GLOBAL_CTX: OnceLock<RwLock<Arc<RenderContext>>> = OnceLock::new();

/// Log what the render cache holds and how its lookups went since startup, at
/// debug level: `RUST_LOG=tauler::render=debug` shows it.
///
/// Sizes are takumi's estimates of what it keeps, not process memory. `high`
/// against `max` says whether [`CACHE_MAX_BYTES`] is anywhere near the right size,
/// and evictions say whether it is too small.
pub fn log_cache_stats() {
    const MIB: f64 = (1 << 20) as f64;
    let stats = with_global_ctx(|ctx| ctx.cache.stats());
    let mib = |bytes: u64| format!("{:.1}", bytes as f64 / MIB);
    let kind = |kind: takumi::prelude::CacheKindStats| {
        format!(
            "{} MiB, {} hits, {} misses, {} evictions",
            mib(kind.current),
            kind.hits,
            kind.misses,
            kind.evictions
        )
    };
    tracing::debug!(
        current_mib = mib(stats.memory.current),
        high_mib = mib(stats.memory.high),
        max_mib = mib(CACHE_MAX_BYTES),
        images = kind(stats.images),
        glyphs = kind(stats.glyphs),
        fonts = kind(stats.fonts),
        "render cache"
    );
}

/// Initialize the global rendering context. Must be called once at startup.
/// Loads fonts into the context before storing it.
pub fn init_global_ctx(font_config: FontConfig) {
    let mut ctx = RenderContext::default();
    rebuild_font_context(&mut ctx, &font_config);
    GLOBAL_CTX.set(RwLock::new(Arc::new(ctx))).ok();
}

/// Rebuild `ctx`'s fonts from scratch for `config`.
///
/// Registration order *is* priority order: [`Fonts::register`] appends to a
/// generic family's list and nothing can replace or remove an entry afterwards.
/// So the configured font is registered before the fontconfig defaults it is
/// meant to override, not after. The symbol fallback is exempt — it is installed
/// as a system font ([`with_symbol_fallback`]), which fallback tries after every
/// registered family.
///
/// With [`FontConfig::files_only`] the middle step is skipped entirely: only the
/// fonts the config names by path are registered, and the symbol fallback is
/// added only when `symbol_path` names one — fontconfig and the system font
/// directories are never consulted, so the font set is the same on every host.
pub(crate) fn rebuild_font_context(ctx: &mut RenderContext, config: &FontConfig) -> FontLoad {
    let symbol = match config.symbol_path.as_deref() {
        Some(path) => Some(path.to_path_buf()),
        None if config.files_only => None,
        None => system_symbol_font(),
    };
    ctx.fonts = with_symbol_fallback(symbol.as_deref());
    ctx.text_metrics = measure::Cache::default();
    apply_font_config(&mut ctx.fonts, config);
    if config.files_only {
        return FontLoad::FilesOnly;
    }
    load_targeted_fonts(&mut ctx.fonts)
}

fn ctx_lock() -> &'static RwLock<Arc<RenderContext>> {
    GLOBAL_CTX
        .get()
        .expect("call init_global_ctx before rendering")
}

/// The current context, with the lock released before the caller uses it.
///
/// A render holds its snapshot for as long as it takes; the lock is held only
/// for the refcount bump.
fn snapshot() -> Arc<RenderContext> {
    Arc::clone(&ctx_lock().read().unwrap())
}

pub fn with_global_ctx<F, R>(f: F) -> R
where
    F: FnOnce(&RenderContext) -> R,
{
    f(&snapshot())
}

/// As [`with_global_ctx`], for the paths that add images to the context.
///
/// Copy-on-write: if a render is holding a snapshot, this clones the context
/// rather than mutating what that render is reading.
pub fn with_global_ctx_mut<F, R>(f: F) -> R
where
    F: FnOnce(&mut RenderContext) -> R,
{
    let mut g = ctx_lock().write().unwrap();
    f(Arc::make_mut(&mut g))
}

/// Update the global rendering context's font configuration at runtime.
///
/// Frames already drawn were drawn with the old fonts. Throwing them away is the
/// worker's job, not this one's — the caller tells it with
/// [`worker::RenderJob::FontsChanged`].
pub fn reload_font_config(font_config: FontConfig) {
    if GLOBAL_CTX.get().is_some() {
        with_global_ctx_mut(|ctx| rebuild_font_context(ctx, &font_config));
    }
}

/// Render `content` into a BGRX framebuffer.
///
/// `width` and `height` are **physical** pixels. `dpr` scales CSS `px` units.
/// The returned buffer is always `width × height × 4` bytes (BGRX).
pub fn render_frame(
    content: &serde_json::Value,
    width: u32,
    height: u32,
    dpr: f32,
) -> Arc<Vec<u8>> {
    render_frame_keyed(content, width, height, dpr, None)
}

/// As [`render_frame`], but with the surface's slice of wallpaper bound as
/// `tauler:root-bg` for the duration of the render.
///
/// Draws every time it is called. Deciding not to draw is [`cache`]'s job, and
/// that is where the backdrop earns its place in the key.
pub fn render_frame_keyed(
    content: &serde_json::Value,
    width: u32,
    height: u32,
    dpr: f32,
    backdrop: Option<&Backdrop>,
) -> Arc<Vec<u8>> {
    let mut pixels = raster(content, width, height, dpr, backdrop);
    rgba_to_bgrx(&mut pixels);
    Arc::new(pixels)
}

/// Reorder RGBA into BGRX in the buffer takumi returned: a frame is megabytes, so a
/// second buffer costs more than the reordering.
///
/// Whole pixels rather than bytes, because the compiler turns this into vector code;
/// swapping byte by byte takes twice as long.
fn rgba_to_bgrx(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let rgba = u32::from_le_bytes(*px);
        let bgrx = ((rgba >> 16) & 0xff) | (rgba & 0xff00) | ((rgba & 0xff) << 16);
        *px = bgrx.to_le_bytes();
    }
}

/// Render `content` into a raw RGBA framebuffer (no channel swap, alpha preserved).
///
/// `width` and `height` are **physical** pixels. `dpr` scales CSS `px` units.
/// The returned buffer is always `width × height × 4` bytes (RGBA).
pub fn render_frame_rgba(
    content: &serde_json::Value,
    width: u32,
    height: u32,
    dpr: f32,
    backdrop: Option<&Backdrop>,
) -> Arc<Vec<u8>> {
    Arc::new(raster(content, width, height, dpr, backdrop))
}

/// The rasterizing itself: what both framebuffer shapes have in common, which is
/// everything except the channel order they come out in.
fn raster(
    content: &serde_json::Value,
    width: u32,
    height: u32,
    dpr: f32,
    backdrop: Option<&Backdrop>,
) -> Vec<u8> {
    raster_keeping(content, width, height, dpr, backdrop, |ctx| &ctx.cache)
}

/// As [`raster`], keeping what the render reuses in the cache `kept_in` picks.
///
/// A surface that cannot be drawn comes out blank: fully transparent, at the size asked for.
fn raster_keeping(
    content: &serde_json::Value,
    width: u32,
    height: u32,
    dpr: f32,
    backdrop: Option<&Backdrop>,
    kept_in: fn(&RenderContext) -> &Cache,
) -> Vec<u8> {
    let global = snapshot();
    let cache = kept_in(&global);
    let draw = |content: &serde_json::Value| {
        let node = parse_layout(content)
            .map_err(|e| tracing::error!(error = %e, "layout parse error"))
            .unwrap_or_else(|_| Node::container(vec![]));
        render(frame_options(
            &global, cache, content, backdrop, node, width, height, dpr,
        ))
    };
    let t = std::time::Instant::now();
    let drawn = match draw(content) {
        Err(Error::ImageResolveError(_)) => draw(&embedded::without_broken_images(
            content,
            &global.fonts,
            cache,
        )),
        drawn => drawn,
    };
    let rgba = match drawn {
        Ok(image) => image.into_raw(),
        // Release builds abort on panic, so one bad surface would take every other down with it.
        Err(error) => {
            tracing::error!(%error, width, height, "could not draw surface, leaving it blank");
            vec![0; width as usize * height as usize * 4]
        }
    };
    tracing::debug!(full_render_us = t.elapsed().as_micros(), "full render");
    rgba
}

/// The options every frame is rendered or measured with: the shared fonts and
/// decoded images, keeping what the render reuses in `cache`, at `width × height` physical pixels with `dpr` scaling CSS `px`,
/// plus `backdrop` bound as `tauler:root-bg` for this render alone, and every
/// Picture `content` names bound under its `tauler:picture/<key>` src
/// ([`picture`]).
///
/// Cloning `images` is a per-entry `Arc` bump, not a pixel copy.
///
/// The binding is render-local: takumi already takes the image map by value, so
/// the crop goes into this render's copy and never into the shared context. A
/// surface with no wallpaper under it simply renders without the key — there is
/// no shared slot for the previous surface's crop to linger in.
#[allow(clippy::too_many_arguments)]
fn frame_options<'a>(
    ctx: &'a RenderContext,
    cache: &Cache,
    content: &serde_json::Value,
    backdrop: Option<&Backdrop>,
    node: Node,
    width: u32,
    height: u32,
    dpr: f32,
) -> RenderOptions<'a> {
    let mut images = ctx.images.clone();
    if let Some(b) = backdrop {
        images.insert(ROOT_BG_KEY.into(), b.image.clone());
    }
    picture::bind(content, dpr, &mut images);
    RenderOptions::builder()
        .fonts(&ctx.fonts)
        .images(images)
        .cache(cache.clone())
        .viewport(Viewport::new((Some(width), Some(height))).with_device_pixel_ratio(dpr))
        .node(node)
        .build()
}

// ---------------------------------------------------------------------------
// Font resolution.
//
// takumi hands us a collection with no system font source, so a font is unusable
// until its files are loaded explicitly. Loading every system family makes each
// render several times slower, so we ask fontconfig for the few files we need.
// ---------------------------------------------------------------------------

/// A nerd-font icon. These live in the Private Use Area, which no text font
/// covers, so they render only if a symbol font is in the fallback chain.
const SYMBOL_PROBE_CODEPOINT: &str = "f015";

fn fc_query(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Font files matching `pattern` — a family name, or a constraint such as
/// `:charset=f015`. Matching is strict: an unknown family yields nothing, where
/// `fc-match` would answer with an arbitrary substitute.
fn matching_files(pattern: &str) -> Vec<std::path::PathBuf> {
    let Some(listing) = fc_query("fc-list", &[pattern, "file"]) else {
        return Vec::new();
    };
    listing
        .lines()
        .filter_map(|line| line.split(':').next())
        .map(|path| std::path::PathBuf::from(path.trim()))
        .filter(|path| path.exists())
        .collect()
}

fn first_matching_file(pattern: &str) -> Option<std::path::PathBuf> {
    matching_files(pattern).into_iter().next()
}

/// The family behind a generic alias like `sans-serif`. Substitution is the
/// point here, which is why this one asks `fc-match`; `fc-list` does not resolve
/// aliases at all.
fn generic_family(alias: &str) -> Option<String> {
    fc_query("fc-match", &["--format", "%{family[0]}", alias])
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
}

/// A font file's bytes: mapped from disk when that is safe, else read into memory.
///
/// Fonts are most of what a small bar would hold: an emoji font alone is over 10 MB.
/// Mapped, only the parts that are used take memory, and the kernel can take those
/// back. But if a mapped file is cut short, reading the lost part kills the process
/// with SIGBUS, and `cp new.ttf old.ttf` does cut the old file short. So only
/// [`installed_by_the_system`] files are mapped: package managers put a new file in
/// the old one's place, which leaves the mapped one whole.
#[derive(Clone)]
enum FontFile {
    Mapped(Arc<memmap2::Mmap>),
    Read(Arc<Vec<u8>>),
}

impl FontFile {
    fn open(path: &Path) -> std::io::Result<Self> {
        let file = std::fs::File::open(path)?;
        if installed_by_the_system(&file.metadata()?) {
            // SAFETY: the bytes must not change while mapped; see the type's docs.
            return Ok(Self::Mapped(Arc::new(unsafe {
                memmap2::Mmap::map(&file)?
            })));
        }
        Ok(Self::Read(Arc::new(std::fs::read(path)?)))
    }

    fn source(&self) -> FontSource<'static> {
        match self {
            Self::Mapped(bytes) => FontSource::from_shared(bytes.clone()),
            Self::Read(bytes) => FontSource::from_shared(bytes.clone()),
        }
    }

    /// Give back the pages registering read: it hashes the whole file. What is drawn
    /// with later is read from disk again.
    fn release_pages(&self) {
        if let Self::Mapped(bytes) = self {
            // SAFETY: the mapping is read-only and backed by the file, so a dropped
            // page comes back with the same bytes.
            let _ = unsafe { bytes.unchecked_advise(memmap2::UncheckedAdvice::DontNeed) };
        }
    }
}

/// Whether only root can change a file, as with fonts a package installed.
fn installed_by_the_system(file: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    file.uid() == 0 && file.mode() & 0o022 == 0
}

/// Register each file's faces, so every weight and style resolves to a real font
/// rather than a synthesised one. Reports whether any face was actually taken.
///
/// A file that cannot be read or decoded is skipped rather than fatal: font sets
/// are discovered from the system, so one bad entry must not cost us the rest.
fn register_files(fonts: &mut Fonts, files: &[PathBuf], generic: Option<GenericFamily>) -> bool {
    let mut registered = false;
    for path in files {
        let Ok(file) = FontFile::open(path) else {
            continue;
        };
        let mut resource = FontResource::new(file.source());
        if let Some(generic) = generic {
            resource = resource.generic_family(generic);
        }
        match fonts.register(resource) {
            Ok(families) => registered |= !families.is_empty(),
            Err(error) => {
                tracing::warn!(path = %path.display(), ?error, "could not register font")
            }
        }
        file.release_pages();
    }
    registered
}

/// Register every face of `family` under `generic`.
fn register_family(fonts: &mut Fonts, family: &str, generic: Option<GenericFamily>) -> bool {
    register_files(fonts, &matching_files(family), generic)
}

/// Expand `~/` in `path` and register the one file it names.
fn register_path_font(fonts: &mut Fonts, path: &str, generic: Option<GenericFamily>) -> bool {
    let path = crate::config::expand_tilde(path);
    register_files(fonts, std::slice::from_ref(&path), generic)
}

/// Register the configured fonts. Runs before [`load_targeted_fonts`] so that it
/// takes precedence — see [`rebuild_font_context`] on why order is priority.
pub(crate) fn apply_font_config(fonts: &mut Fonts, config: &FontConfig) {
    // `primary_path` names one exact file; `primary` names a family, which is
    // registered with all of its faces.
    if let Some(path) = &config.primary_path {
        register_path_font(fonts, path, Some(GenericFamily::SANS_SERIF));
    } else if let Some(primary) = config.primary.as_deref() {
        register_family(fonts, primary, Some(GenericFamily::SANS_SERIF));
    }

    if let Some(emoji) = config.emoji.as_deref() {
        register_family(fonts, emoji, Some(GenericFamily::EMOJI));
    }

    for extra in &config.extra {
        match extra {
            ExtraFont::Name(name) => {
                register_family(fonts, name, None);
            }
            ExtraFont::Path { path } => {
                register_path_font(fonts, path, None);
            }
        }
    }
}

/// A font set with the symbol font at `path` behind every other family. Parley
/// picks a font per cluster by coverage, so this only catches codepoints no other
/// font can render.
///
/// The symbol font goes in as a system font, which takumi takes only when the set
/// is created — hence a constructor, called before anything is registered. Fallback
/// tries a system font after every registered family, however many are registered
/// later. A file that cannot be read or decoded costs the symbols, not the set.
fn with_symbol_fallback(path: Option<&Path>) -> Fonts {
    let Some(path) = path else {
        return Fonts::default();
    };
    let fonts = FontFile::open(path)
        .map_err(|error| error.to_string())
        .and_then(|file| {
            let fonts = Fonts::with_system_fonts([FontResource::new(file.source())])
                .map_err(|error| format!("{error:?}"));
            file.release_pages();
            fonts
        });
    fonts.unwrap_or_else(|error| {
        tracing::warn!(path = %path.display(), error, "could not load the symbol font");
        Fonts::default()
    })
}

/// The symbol font fontconfig knows of, for a config that names none by path.
///
/// Not consulted under `files_only`: no file, no symbol font, so the result does
/// not depend on what the host has installed.
fn system_symbol_font() -> Option<PathBuf> {
    // The symbols-only font carries icon ranges alone, so it can never shadow a
    // text glyph; failing that, take whatever covers the probe icon.
    first_matching_file("Symbols Nerd Font Mono")
        .or_else(|| first_matching_file(&format!(":charset={SYMBOL_PROBE_CODEPOINT}")))
}

/// Which font set [`rebuild_font_context`] ended up installing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontLoad {
    /// fontconfig resolved the generic families; the font set stays tiny.
    Targeted,
    /// No fontconfig, so every system font was registered instead.
    SystemFallback,
    /// `files_only`: nothing from the host, only the files the config named.
    FilesOnly,
}

/// Register the few families the bar draws with and map each to its generic.
pub fn load_targeted_fonts(fonts: &mut Fonts) -> FontLoad {
    let mut loaded_any = false;
    for (generic, alias) in [
        (GenericFamily::SANS_SERIF, "sans-serif"),
        (GenericFamily::MONOSPACE, "monospace"),
        (GenericFamily::EMOJI, "emoji"),
    ] {
        let Some(family) = generic_family(alias) else {
            continue;
        };
        loaded_any |= register_family(fonts, &family, Some(generic));
    }

    // Where there is no fontconfig — macOS, a bare container — fall back to every
    // font on the system: slower to start and per render, but it renders.
    if !loaded_any {
        register_system_fonts(fonts);
        return FontLoad::SystemFallback;
    }
    FontLoad::Targeted
}

/// Font directories searched when fontconfig is unavailable.
const SYSTEM_FONT_DIRS: &[&str] = &[
    "/System/Library/Fonts",
    "/Library/Fonts",
    "/usr/share/fonts",
    "/usr/local/share/fonts",
];

/// As [`SYSTEM_FONT_DIRS`], relative to the user's home directory.
const HOME_FONT_DIRS: &[&str] = &["Library/Fonts", ".local/share/fonts", ".fonts"];

/// Extensions parley can decode from a plain byte blob.
const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "ttc", "otc"];

/// Register every font in the platform's font directories.
///
/// takumi has no notion of a system font source — a font is invisible until it is
/// registered from its bytes — so the directories are walked here. Only reached
/// when fontconfig answered nothing, where the alternative is rendering no text.
fn register_system_fonts(fonts: &mut Fonts) {
    let mut dirs: Vec<PathBuf> = SYSTEM_FONT_DIRS.iter().map(PathBuf::from).collect();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.extend(HOME_FONT_DIRS.iter().map(|dir| Path::new(&home).join(dir)));
    }

    let mut files = Vec::new();
    for dir in &dirs {
        collect_font_files(dir, &mut files);
    }
    register_files(fonts, &files, None);
}

/// Every font file at or below `dir`. A missing or unreadable directory yields
/// nothing — the list is a union of candidates, most of which will not exist.
fn collect_font_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_font_files(&path, out);
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| FONT_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        {
            out.push(path);
        }
    }
}

/// Load the image files `layout` names that are not loaded yet.
///
/// Runs on every tick, so it looks before it writes: taking the context for writing
/// copies it whenever a render holds a snapshot.
pub fn preload_layout_images(layout: &serde_json::Value) {
    // The snapshot has to be gone before the write, or it forces that copy itself.
    let nothing_to_load = unloaded_images(layout, &snapshot()).is_empty();
    if nothing_to_load {
        return;
    }
    with_global_ctx_mut(|global| preload_layout_images_impl(layout, global));
}

/// What `content` shows that its tree does not tell: the tree is the same before and
/// after a Picture arrives or an image file loads, the pixels are not.
///
/// Read it before drawing, so a frame is never older than its stamp. Only comparable
/// between equal contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImageStamp {
    /// [`picture::frame_stamp`]: 0 when the content names no Picture.
    pictures: u64,
    /// How many of the `<img>`s naming an image file have it loaded. A count is enough
    /// because a loaded file is never replaced or dropped ([`unloaded_images`]).
    loaded_files: usize,
}

/// The [`ImageStamp`] of `content` now. Runs per surface per tick, so content naming
/// no image file leaves the global context alone.
pub(crate) fn image_stamp(content: &serde_json::Value) -> ImageStamp {
    let files = named_image_files(content);
    let loaded_files = if files.is_empty() {
        0
    } else {
        with_global_ctx(|global| {
            let loaded = files.iter().filter(|src| global.images.contains_key(**src));
            loaded.count()
        })
    };
    ImageStamp {
        pictures: picture::frame_stamp(content),
        loaded_files,
    }
}

/// The src of every `<img>` in `content` that names an image file, in tree order.
fn named_image_files(content: &serde_json::Value) -> Vec<&str> {
    fn walk<'a>(value: &'a serde_json::Value, srcs: &mut Vec<&'a str>) {
        match value {
            serde_json::Value::Object(map) => {
                if map.get("type").and_then(|t| t.as_str()) == Some("img") {
                    let src = map.get("src").and_then(|s| s.as_str());
                    srcs.extend(src.filter(|src| is_image_file(src)));
                    return; // <img> is terminal
                }
                for v in map.values() {
                    walk(v, srcs);
                }
            }
            serde_json::Value::Array(arr) => {
                for v in arr {
                    walk(v, srcs);
                }
            }
            _ => {}
        }
    }

    let mut srcs = Vec::new();
    walk(content, &mut srcs);
    srcs
}

fn is_image_file(src: &str) -> bool {
    // `tauler:` names are resources tauler binds itself, not files to read —
    // `tauler:root-bg` and `tauler:picture/<key>` are bound per render by
    // `frame_options`. The scheme is what makes it impossible for a file of that
    // name to shadow one (ADR 0016).
    !["http://", "https://", "data:", crate::scheme::SCHEME]
        .iter()
        .any(|prefix| src.starts_with(prefix))
}

/// The image files `layout` names that `global` does not hold, each listed once.
fn unloaded_images<'a>(layout: &'a serde_json::Value, global: &RenderContext) -> Vec<&'a str> {
    let mut srcs = named_image_files(layout);
    srcs.sort_unstable();
    srcs.dedup();
    srcs.retain(|src| {
        // Called on every tick, so an already-loaded path must not be re-read
        // and re-decoded. Keyed by src alone: a file that changes on disk keeps
        // its first contents until tauler restarts, which is the same bargain
        // as the font set and cheaper than stat-ing every image every tick.
        if global.images.contains_key(*src) {
            return false;
        }
        // Only an image that failed is stat-ed, to try it again once its file changes.
        match global.image_failures.get(*src) {
            Some(failure) => failure.file != FileStamp::of(src),
            None => true,
        }
    });
    srcs
}

fn preload_layout_images_impl(layout: &serde_json::Value, global: &mut RenderContext) {
    for src in unloaded_images(layout, global) {
        // Before the read, so that a write landing between the two is noticed.
        let file = FileStamp::of(src);
        let bytes = match std::fs::read(src) {
            Ok(bytes) => bytes,
            Err(error) => {
                if is_new_image_failure(&mut global.image_failures, src, error.to_string(), None) {
                    if error.kind() == std::io::ErrorKind::NotFound {
                        tracing::warn!(src, "image file not found");
                    } else {
                        tracing::warn!(src, %error, "could not read image file");
                    }
                }
                continue;
            }
        };
        // Through the cache rather than `ImageSource::from_bytes`: an SVG decoded
        // without one has nowhere to keep its rasters, so it re-rasterizes on
        // every render.
        let decoded = global.cache.decode_image(&bytes, ImageCacheMode::Auto);
        // For a still bitmap that reads only the header, and broken pixels would
        // panic the render that draws them. Decode them once here to find out.
        let checked = match decoded {
            Ok(ImageSource::Encoded(_)) => ImageSource::from_bytes(&bytes).and(decoded),
            _ => decoded,
        };
        match checked {
            Ok(image) => {
                global.image_failures.remove(src);
                global.images.insert(src.into(), image);
            }
            Err(error) => {
                if is_new_image_failure(&mut global.image_failures, src, error.to_string(), file) {
                    if let Some(format) = undecodable_format(&bytes) {
                        tracing::warn!(src, "tauler cannot decode {format} images");
                    } else {
                        tracing::warn!(src, %error, "could not decode image file");
                    }
                }
            }
        }
    }
}

/// Name a common format takumi has no decoder for, from its magic bytes. Only
/// meaningful once a decode has failed.
fn undecodable_format(bytes: &[u8]) -> Option<&'static str> {
    const MAGIC: &[(&[u8], &str)] = &[
        (b"BM", "BMP"),
        (b"II*\0", "TIFF"),
        (b"MM\0*", "TIFF"),
        (b"\0\0\x01\0", "ICO"),
        (b"\xFF\x0A", "JPEG XL"),
        (b"\0\0\0\x0CJXL \r\n\x87\n", "JPEG XL"),
    ];
    if let Some((_, format)) = MAGIC.iter().find(|(magic, _)| bytes.starts_with(magic)) {
        return Some(format);
    }
    // ISO-BMFF: a box size, `ftyp`, then the brand.
    if bytes.get(4..8) != Some(b"ftyp".as_slice()) {
        return None;
    }
    match bytes.get(8..12)? {
        b"avif" | b"avis" => Some("AVIF"),
        b"heic" | b"heix" => Some("HEIC"),
        _ => None,
    }
}

/// Remember why `src` failed and the `file` it failed with; false if that reason is
/// the one already reported.
fn is_new_image_failure(
    failures: &mut HashMap<Arc<str>, ImageFailure>,
    src: &str,
    reason: String,
    file: Option<FileStamp>,
) -> bool {
    let failure = ImageFailure { reason, file };
    match failures.get_mut(src) {
        Some(known) => std::mem::replace(known, failure).reason != known.reason,
        None => {
            failures.insert(src.into(), failure);
            true
        }
    }
}

/// Render `content` as a vector SVG document, `width` CSS pixels wide and as tall
/// as the content lays out.
///
/// Not a Frame in `CONTEXT.md`'s sense — a Frame is finished pixels, and this is
/// markup — which is why the name sits outside the `render_frame` family.
///
/// The one caller is `tauler-screenshot`. The auto height is what replaced its
/// crop: the raster path had to draw on an oversized scratch canvas and cut the
/// content back out of the pixels, where the SVG document simply ends where the
/// layout does. No dpr either — the output is vector, so scaling belongs to
/// whatever rasterizes it.
pub fn render_svg_document(content: &serde_json::Value, width: u32) -> String {
    let node = parse_layout(content)
        .map_err(|e| tracing::error!(error = %e, "layout parse error"))
        .unwrap_or_else(|_| Node::container(vec![]));
    with_global_ctx(|global| {
        let options = SvgOptions::builder()
            .fonts(&global.fonts)
            .images(global.images.clone())
            .cache(global.cache.clone())
            .viewport(Viewport::new((Some(width), None)))
            .node(node)
            .build();
        render_svg(options).expect("render_svg")
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_font_config, init_global_ctx, FontConfig, Fonts, RenderContext};
    use crate::config::ExtraFont;

    // -----------------------------------------------------------------------
    // Font coverage: the registered set is deliberately tiny (see
    // load_targeted_fonts), so these tests guard the things that smallness can
    // silently break — symbol/PUA fallback, real weight faces, and honouring the
    // configured family.
    //
    // They assert on rendered output rather than on the font set itself: takumi
    // exposes no way to enumerate what a `Fonts` holds, and pixels are the
    // behaviour we actually care about.
    // -----------------------------------------------------------------------

    /// A nerd-font glyph (Private Use Area) — no normal text font covers these.
    const NERD_HOME: &str = "\u{f015}";
    const NERD_FOLDER: &str = "\u{e5ff}";

    fn ink(pixels: &[u8]) -> usize {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] != 0)
            .count()
    }

    /// Ink for `text` rendered against an explicit font set. Tests can't rely on
    /// the process-global GLOBAL_CTX: it is a OnceLock shared by every test in
    /// this binary, so whichever test runs first fixes its font config.
    fn ink_of(fonts: &Fonts, text: &str, weight: u32) -> usize {
        use takumi::prelude::{RenderOptions, Viewport};
        use takumi::render;

        let content = serde_json::json!({
            "type": "div",
            "style": {"width": 120, "height": 48},
            "children": [{
                "type": "span",
                "style": {"fontSize": 28, "color": "white", "fontWeight": weight},
                "children": [text]
            }]
        });
        let node = crate::layout::parse_layout(&content).expect("probe layout should parse");
        let options = RenderOptions::builder()
            .fonts(fonts)
            .viewport(Viewport::new((Some(120), Some(48))))
            .node(node)
            .build();
        ink(&render(options).expect("render").into_raw())
    }

    /// Like [`ink_of`], but addresses `family` directly via `font-family` instead of
    /// leaving it to whatever the sans-serif generic resolves to — the only way to prove
    /// a specific named family is resolvable rather than just "some font is default".
    fn ink_of_family(fonts: &Fonts, text: &str, weight: u32, family: &str) -> usize {
        use takumi::prelude::{RenderOptions, Viewport};
        use takumi::render;

        let content = serde_json::json!({
            "type": "div",
            "style": {"width": 120, "height": 48},
            "children": [{
                "type": "span",
                "style": {
                    "fontSize": 28,
                    "color": "white",
                    "fontWeight": weight,
                    "fontFamily": family
                },
                "children": [text]
            }]
        });
        let node = crate::layout::parse_layout(&content).expect("probe layout should parse");
        let options = RenderOptions::builder()
            .fonts(fonts)
            .viewport(Viewport::new((Some(120), Some(48))))
            .node(node)
            .build();
        ink(&render(options).expect("render").into_raw())
    }

    /// Like [`ink_of_family`], but drives the real layout-file-author path instead of a
    /// hand-set `style.fontFamily`: `class` is a plain string (e.g. `"font-[Lora]"`) run
    /// through `resolve_theme_tokens` — the only thing it rewrites is a theme token, so
    /// an arbitrary Tailwind class like `font-[Name]` passes through untouched — and
    /// then `parse_layout`, which is where takumi's own class engine (not tauler code)
    /// turns `font-[Name]` into a resolved `font-family`.
    fn ink_of_class(fonts: &Fonts, text: &str, weight: u32, class: &str) -> usize {
        use takumi::prelude::{RenderOptions, Viewport};
        use takumi::render;

        let mut content = serde_json::json!({
            "type": "div",
            "style": {"width": 120, "height": 48},
            "children": [{
                "type": "span",
                "class": class,
                "style": {"fontSize": 28, "color": "white", "fontWeight": weight},
                "children": [text]
            }]
        });
        crate::theme::resolver::resolve_theme_tokens(
            &mut content,
            &crate::theme::Theme::default_theme(),
        );
        let node = crate::layout::parse_layout(&content).expect("probe layout should parse");
        let options = RenderOptions::builder()
            .fonts(fonts)
            .viewport(Viewport::new((Some(120), Some(48))))
            .node(node)
            .build();
        ink(&render(options).expect("render").into_raw())
    }

    /// Resolves a fontconfig pattern (e.g. `"sans-serif"`) to the real file fontconfig
    /// would pick for it, via the `fc-match` CLI. Returns `None` if `fc-match` isn't
    /// available or the resolved path doesn't exist.
    fn fc_match_path(pattern: &str) -> Option<std::path::PathBuf> {
        let out = std::process::Command::new("fc-match")
            .args(["--format", "%{file}", pattern])
            .output()
            .ok()?;
        let s = String::from_utf8(out.stdout).ok()?;
        let p = std::path::PathBuf::from(s.trim());
        p.exists().then_some(p)
    }

    /// Only the fontconfig-resolved generics, as `load_targeted_fonts` installs them.
    fn targeted_fonts() -> Fonts {
        let mut fonts = Fonts::default();
        super::load_targeted_fonts(&mut fonts);
        fonts
    }

    /// The full set the bar renders with, exactly as startup builds it.
    fn fonts_for(config: &FontConfig) -> Fonts {
        let mut ctx = RenderContext::default();
        super::rebuild_font_context(&mut ctx, config);
        ctx.fonts
    }

    fn config_with_primary(primary: &str) -> FontConfig {
        FontConfig {
            primary: Some(primary.to_string()),
            emoji: None,
            primary_path: None,
            symbol_path: None,
            extra: Vec::new(),
            files_only: false,
        }
    }

    /// True when two different PUA codepoints render as two different shapes.
    /// A missing-glyph box is identical for every codepoint, so equal ink means
    /// both fell back to tofu.
    fn renders_distinct_symbol_glyphs(fonts: &Fonts) -> bool {
        let home = ink_of(fonts, NERD_HOME, 400);
        let folder = ink_of(fonts, NERD_FOLDER, 400);
        home > 0 && folder > 0 && home != folder
    }

    /// Ask fontconfig whether any installed font actually covers a codepoint.
    /// `fc-list` filters strictly on charset (unlike `fc-match`, which always
    /// answers with *something*).
    ///
    /// Dot-prefixed families are skipped: macOS's `.LastResort` claims to cover
    /// everything but draws one placeholder box for every codepoint.
    fn any_font_covers(codepoint_hex: &str) -> bool {
        std::process::Command::new("fc-list")
            .args([&format!(":charset={codepoint_hex}"), "family"])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout).lines().any(|family| {
                    !family.trim().is_empty() && !family.trim_start().starts_with('.')
                })
            })
            .unwrap_or(false)
    }

    /// First of `candidates` that fontconfig reports as genuinely installed.
    fn installed_family(candidates: &[&str]) -> Option<String> {
        candidates
            .iter()
            .find(|family| {
                std::process::Command::new("fc-list")
                    .args([family, "family"])
                    .output()
                    .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
                    .unwrap_or(false)
            })
            .map(|f| (*f).to_string())
    }

    #[test]
    fn symbol_glyphs_outside_the_targeted_fonts_still_render() {
        if !any_font_covers("f015") {
            eprintln!("SKIP: no installed font covers U+F015 (no nerd font on this system)");
            return;
        }
        let fonts = fonts_for(&FontConfig::default());
        assert!(
            renders_distinct_symbol_glyphs(&fonts),
            "U+F015 and U+E5FF rendered identically (or blank) — the targeted font \
             set has no symbol fallback, so PUA glyphs come out as tofu"
        );
    }

    /// The docs screenshots are rendered on CI runners that have no Nerd Font
    /// installed, so the fontconfig lookup in `append_symbol_fallback` finds
    /// nothing there and every `<Icon>` comes out as tofu. `symbol_path` is the
    /// route that does not depend on the host: the caller names the symbol font
    /// file directly (tauler-screenshot points it at the vendored copy) and
    /// fontconfig is never consulted for it.
    ///
    /// Deliberately never skipped — the whole point is that it must pass on a
    /// machine with no Nerd Font. Inter is given by file too, so text layout has
    /// a real primary without depending on fontconfig for that either.
    #[test]
    fn a_symbol_font_given_by_path_renders_without_fontconfig() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts");
        let inter = assets.join("inter/InterVariable.ttf");
        let symbols = assets.join("symbols-nerd-font/SymbolsNerdFontMono-Regular.ttf");
        assert!(
            inter.exists(),
            "vendored Inter missing at {}",
            inter.display()
        );
        assert!(
            symbols.exists(),
            "vendored Symbols Nerd Font missing at {}",
            symbols.display()
        );

        let fonts = fonts_for(&FontConfig {
            primary_path: Some(inter.to_string_lossy().to_string()),
            symbol_path: Some(symbols),
            ..Default::default()
        });

        assert!(
            renders_distinct_symbol_glyphs(&fonts),
            "U+F015 and U+E5FF rendered identically (or blank) with symbol_path set — \
             the symbol font named by file was never registered as the last-resort \
             fallback, so <Icon> is tofu wherever fontconfig has no Nerd Font (CI)"
        );
    }

    /// The docs screenshots are committed baselines regenerated on three hosts
    /// (Linux CI, macOS CI, a contributor's laptop) and must hash identically on
    /// all of them. Pinning `primary_path` and `symbol_path` is not enough for
    /// that: `rebuild_font_context` still layers the host's fontconfig generics
    /// (or, without fontconfig, every system font) on top, and a glyph the pinned
    /// fonts lack — or a generic they never claimed — is then filled from whatever
    /// the host happens to have. `files_only` is the switch that stops that.
    ///
    /// Proven by absence: with `files_only` and no paths at all, nothing may be
    /// registered, so plain text must draw zero ink. The control half shows the
    /// same probe does draw with the default config, so the zero is meaningful
    /// rather than a broken probe.
    #[test]
    fn files_only_registers_nothing_from_the_host() {
        let fonts = fonts_for(&FontConfig {
            files_only: true,
            ..Default::default()
        });
        assert_eq!(
            ink_of(&fonts, "Hello", 400),
            0,
            "text drew ink with files_only and no font paths configured — a host font \
             leaked in, so the render still depends on what the machine has installed"
        );

        if fc_match_path("sans-serif").is_none() {
            eprintln!("SKIP (control only): fc-match sans-serif unavailable");
            return;
        }
        assert!(
            ink_of(&fonts_for(&FontConfig::default()), "Hello", 400) > 0,
            "control: the default config drew nothing, so the zero-ink assertion \
             above proves nothing about files_only"
        );
    }

    /// The other half of `files_only`: shutting the host out must not shut out
    /// the fonts the caller named. tauler-screenshot pins Inter and the Symbols
    /// Nerd Font by file and expects both text and `<Icon>` glyphs to come from
    /// exactly those files — if `files_only` also skipped the configured paths,
    /// every docs screenshot would be blank.
    #[test]
    fn files_only_still_renders_text_and_icons_from_the_named_files() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts");
        let inter = assets.join("inter/InterVariable.ttf");
        let symbols = assets.join("symbols-nerd-font/SymbolsNerdFontMono-Regular.ttf");
        assert!(
            inter.exists(),
            "vendored Inter missing at {}",
            inter.display()
        );
        assert!(
            symbols.exists(),
            "vendored Symbols Nerd Font missing at {}",
            symbols.display()
        );

        let fonts = fonts_for(&FontConfig {
            files_only: true,
            primary_path: Some(inter.to_string_lossy().to_string()),
            symbol_path: Some(symbols),
            ..Default::default()
        });

        assert!(
            ink_of(&fonts, "Hello", 400) > 0,
            "text drew nothing with files_only and primary_path set — the font named \
             by file was skipped along with the host fonts"
        );
        assert!(
            renders_distinct_symbol_glyphs(&fonts),
            "U+F015 and U+E5FF rendered identically (or blank) with files_only and \
             symbol_path set — the symbol font named by file was not registered as \
             the last-resort fallback"
        );
    }

    #[test]
    fn targeted_fonts_provide_distinct_regular_and_bold_faces() {
        let fonts = targeted_fonts();
        let regular = ink_of(&fonts, "ABC", 400);
        if regular == 0 {
            eprintln!("SKIP: no fonts loaded (fontconfig unavailable?)");
            return;
        }
        let bold = ink_of(&fonts, "ABC", 700);
        assert_ne!(
            regular, bold,
            "weight 400 and 700 rendered identically — only one face of the family \
             was registered, so font-weight has no effect"
        );
    }

    #[test]
    fn configured_primary_family_name_is_applied() {
        let Some(family) =
            installed_family(&["JetBrains Mono", "Liberation Serif", "DejaVu Serif"])
        else {
            eprintln!("SKIP: none of the candidate primary fonts are installed");
            return;
        };
        let default_fonts = fonts_for(&FontConfig::default());
        let configured = fonts_for(&config_with_primary(&family));

        assert!(
            ink_of(&configured, "ABC", 400) > 0,
            "configured primary family {family:?} was never registered"
        );
        assert_ne!(
            ink_of(&default_fonts, "ABC", 400),
            ink_of(&configured, "ABC", 400),
            "text renders identically after switching primary to {family:?} — \
             the configured family is being ignored"
        );
    }

    /// `config.extra` entries are addressed directly by family name in layout files
    /// (`font-[Name]`), not through a generic bucket like sans-serif/monospace/emoji —
    /// so this must prove the family is resolvable by name, not merely that the sans-
    /// serif default (unrelated to `extra`) still renders something.
    #[test]
    fn apply_font_config_registers_extra_named_fonts() {
        let Some(extra_family) =
            installed_family(&["JetBrains Mono", "Liberation Serif", "DejaVu Serif"])
        else {
            eprintln!("SKIP: none of the candidate extra fonts are installed");
            return;
        };

        let baseline_ink = ink_of_family(
            &fonts_for(&FontConfig::default()),
            "ABC",
            400,
            &extra_family,
        );

        let configured = fonts_for(&FontConfig {
            extra: vec![ExtraFont::Name(extra_family.clone())],
            ..Default::default()
        });
        let configured_ink = ink_of_family(&configured, "ABC", 400, &extra_family);

        assert!(
            configured_ink > 0,
            "text addressed directly at font-family: {extra_family:?} drew nothing — \
             it was never registered by apply_font_config even though it was listed \
             in config.extra"
        );
        assert_ne!(
            baseline_ink, configured_ink,
            "font-family: {extra_family:?} rendered identically with and without it \
             listed in config.extra — the family isn't actually being registered, \
             whatever drew this text came from somewhere else (e.g. the sans-serif \
             default)"
        );
    }

    /// `apply_font_config_registers_extra_named_fonts` proves the family is registered
    /// by writing `style.fontFamily` directly — but that is never how a layout file
    /// actually addresses it. The real path is a `class="font-[Name]"` string, which
    /// takes a different route entirely: it survives `resolve_theme_tokens` (only theme
    /// tokens are rewritten there; `font-[Name]` isn't one) and is resolved by takumi's
    /// own Tailwind class engine inside `parse_layout`, not by any tauler code. This
    /// proves that full chain, end to end.
    #[test]
    fn extra_font_resolves_through_font_arbitrary_class_end_to_end() {
        let Some(extra_family) =
            installed_family(&["JetBrains Mono", "Liberation Serif", "DejaVu Serif"])
        else {
            eprintln!("SKIP: none of the candidate extra fonts are installed");
            return;
        };
        // Tailwind's arbitrary-value syntax reads `_` as a space.
        let class = format!("font-[{}]", extra_family.replace(' ', "_"));

        let baseline_ink = ink_of_class(&fonts_for(&FontConfig::default()), "ABC", 400, &class);

        let configured = fonts_for(&FontConfig {
            extra: vec![ExtraFont::Name(extra_family.clone())],
            ..Default::default()
        });
        let configured_ink = ink_of_class(&configured, "ABC", 400, &class);

        assert!(
            configured_ink > 0,
            "text addressed via class {class:?} drew nothing — the class-driven \
             font-[Name] path never resolved to a registered font"
        );
        assert_ne!(
            baseline_ink, configured_ink,
            "text rendered identically via class {class:?} with and without \
             {extra_family:?} listed in config.extra — the class-driven path isn't \
             actually reaching the registered font, whatever drew this text came from \
             somewhere else (e.g. the sans-serif default)"
        );
    }

    /// `ExtraFont::Path { path }` is the escape hatch for a font that lives outside
    /// fontconfig's search directories entirely — the whole point of that case is
    /// files a `~/…` path is likely to name, so registration is worthless unless the
    /// tilde is expanded first. Proves both together, the same differential way
    /// `apply_font_config_registers_extra_named_fonts` proves the `Name` variant and
    /// `apply_font_config_expands_tilde_in_primary_path` proves tilde expansion: the
    /// family is resolvable by name via the `~/…` path AND it wasn't already
    /// resolvable some other way (e.g. already sitting in the targeted default set).
    #[test]
    fn apply_font_config_registers_extra_path_fonts_with_tilde_expansion() {
        let Some(extra_family) =
            installed_family(&["JetBrains Mono", "Liberation Serif", "DejaVu Serif"])
        else {
            eprintln!("SKIP: none of the candidate extra fonts are installed");
            return;
        };
        let Some(real_font) = super::first_matching_file(&extra_family) else {
            eprintln!("SKIP: fc-list reported {extra_family:?} installed but no file for it");
            return;
        };

        // Copy the real font into a fake HOME so it can be referenced as
        // `~/<name>`, then point HOME there.
        //
        // SAFETY: HOME is process-wide and this test mutates it, but
        // crate::config::HOME_ENV_LOCK serializes every test in the crate that
        // touches HOME (see
        // `config::tests::expand_tilde_expands_only_a_leading_home_slash`), so
        // no other thread can observe or clobber it while this guard is held.
        let _guard = crate::config::HOME_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let fake_home = tempfile::tempdir().expect("tempdir");
        let file_name = real_font.file_name().expect("font path has a file name");
        std::fs::copy(&real_font, fake_home.path().join(file_name))
            .expect("copy font into fake HOME");
        let tilde_path = format!("~/{}", file_name.to_string_lossy());

        unsafe { std::env::set_var("HOME", fake_home.path()) };

        let baseline_ink = ink_of_family(
            &fonts_for(&FontConfig::default()),
            "ABC",
            400,
            &extra_family,
        );

        let configured = fonts_for(&FontConfig {
            extra: vec![ExtraFont::Path { path: tilde_path }],
            ..Default::default()
        });
        let configured_ink = ink_of_family(&configured, "ABC", 400, &extra_family);

        assert!(
            configured_ink > 0,
            "text addressed directly at font-family: {extra_family:?} drew nothing — \
             the ~/-path extra font was never registered by apply_font_config"
        );
        assert_ne!(
            baseline_ink, configured_ink,
            "font-family: {extra_family:?} rendered identically with and without the \
             ~/-path extra font listed in config.extra — either the path was never \
             registered, or the tilde was never expanded so it silently no-opped"
        );
    }

    /// Guards the choice of `fc-list` over `fc-match` for family lookups:
    /// `fc-match` answers an unknown name with an arbitrary substitute.
    #[test]
    fn unknown_primary_family_name_is_ignored_not_silently_substituted() {
        let fonts = fonts_for(&FontConfig::default());
        let before = ink_of(&fonts, "ABC", 400);
        if before == 0 {
            eprintln!("SKIP: no fonts loaded (fontconfig unavailable?)");
            return;
        }

        let unknown = fonts_for(&config_with_primary("Totally Fake Font XYZ"));

        assert_eq!(
            before,
            ink_of(&unknown, "ABC", 400),
            "an unknown family name must leave rendering untouched"
        );
    }

    #[test]
    fn reloading_the_font_config_applies_it_and_keeps_symbol_glyphs() {
        let Some(family) =
            installed_family(&["JetBrains Mono", "Liberation Serif", "DejaVu Serif"])
        else {
            eprintln!("SKIP: none of the candidate primary fonts are installed");
            return;
        };
        let mut ctx = RenderContext::default();
        super::rebuild_font_context(&mut ctx, &FontConfig::default());
        let before = ink_of(&ctx.fonts, "ABC", 400);
        if before == 0 {
            eprintln!("SKIP: no fonts loaded (fontconfig unavailable?)");
            return;
        }

        super::rebuild_font_context(&mut ctx, &config_with_primary(&family));

        assert_ne!(
            before,
            ink_of(&ctx.fonts, "ABC", 400),
            "reloading the font config had no visible effect — the new fonts never \
             replaced the old ones"
        );
        assert!(
            renders_distinct_symbol_glyphs(&ctx.fonts) || !any_font_covers("f015"),
            "the symbol fallback was lost when the font config was reloaded"
        );
    }

    #[test]
    fn apply_font_config_maps_emoji_generic_family_when_font_is_present() {
        let Some(family) = installed_family(&["Noto Color Emoji", "Apple Color Emoji"]) else {
            eprintln!("SKIP: no colour emoji font found on this system");
            return;
        };
        let mut fonts = Fonts::default();
        apply_font_config(
            &mut fonts,
            &FontConfig {
                emoji: Some(family.clone()),
                primary: None,
                primary_path: None,
                symbol_path: None,
                extra: Vec::new(),
                files_only: false,
            },
        );
        assert!(
            ink_of(&fonts, "👋", 400) > 0,
            "an emoji drew nothing after {family:?} was configured — the emoji \
             generic family was never mapped"
        );
    }

    #[test]
    fn apply_font_config_maps_sans_serif_generic_family_when_primary_font_is_present() {
        let Some(family) = installed_family(&["Adwaita Sans", "DejaVu Sans", "Liberation Sans"])
        else {
            eprintln!("SKIP: none of the candidate sans-serif fonts are installed");
            return;
        };
        let mut fonts = Fonts::default();
        apply_font_config(&mut fonts, &config_with_primary(&family));
        assert!(
            ink_of(&fonts, "ABC", 400) > 0,
            "text drew nothing with only {family:?} registered — the sans-serif \
             generic family was never mapped"
        );
    }

    /// `Fonts::register` appends and nothing can replace an entry, so switching
    /// the primary font only takes effect through a *rebuild*. This guards that
    /// `rebuild_font_context` really does start from an empty set.
    #[test]
    fn rebuilding_with_a_different_primary_font_remaps_sans_serif() {
        // An unknown family leaves the previous mapping untouched, so both
        // candidates must actually be installed or this compares a value to itself.
        let installed: Vec<String> = ["Adwaita Sans", "Liberation Serif", "Helvetica", "Georgia"]
            .iter()
            .filter_map(|f| installed_family(&[f]))
            .collect();
        let (Some(first_family), Some(second_family)) = (installed.first(), installed.get(1))
        else {
            eprintln!(
                "SKIP: need two installed candidate families, found {}",
                installed.len()
            );
            return;
        };

        let mut ctx = RenderContext::default();
        super::rebuild_font_context(&mut ctx, &config_with_primary(first_family));
        let first_ink = ink_of(&ctx.fonts, "ABC", 400);

        super::rebuild_font_context(&mut ctx, &config_with_primary(second_family));
        let second_ink = ink_of(&ctx.fonts, "ABC", 400);

        assert!(first_ink > 0, "{first_family} should map sans-serif");
        assert_ne!(
            first_ink, second_ink,
            "rebuilding with {second_family} should remap sans-serif away from {first_family}"
        );
    }

    /// `apply_font_config` must expand a leading `~/` in `primary_path` before
    /// handing it to `register_files` (which reads the path with
    /// `std::fs::read` and silently skips whatever it can't find).
    ///
    /// A single font can't prove this: `rebuild_font_context` always follows
    /// `apply_font_config` with `load_targeted_fonts`, which registers a real
    /// system sans-serif font regardless, so `ink_of("ABC") > 0` alone is true
    /// whether or not `primary_path` ever resolved. Instead, as in
    /// `rebuilding_with_a_different_primary_font_remaps_sans_serif` above, two
    /// *different* real fonts are each pointed to by a `~/…` path; if tilde
    /// expansion works, `apply_font_config` registers each one with priority
    /// over the fontconfig default, so the two rebuilds render "ABC"
    /// differently. If tilde expansion is missing, both `primary_path`
    /// registrations silently no-op, both rebuilds fall through to the same
    /// fontconfig default, and the inks come out equal.
    #[test]
    fn apply_font_config_expands_tilde_in_primary_path() {
        let sans_path = fc_match_path("sans-serif");
        let mono_path = fc_match_path("monospace");

        let (first_font, second_font) = match (sans_path, mono_path) {
            (Some(s), Some(m)) if s != m => (s, m),
            _ => {
                eprintln!("SKIP: could not resolve two distinct font paths via fc-match");
                return;
            }
        };

        // Copy both real fonts into a fake HOME so each can be referenced as
        // `~/<name>`, then point HOME there.
        //
        // SAFETY: HOME is process-wide and this test mutates it, but
        // crate::config::HOME_ENV_LOCK serializes every test in the crate that
        // touches HOME (see
        // `config::tests::expand_tilde_expands_only_a_leading_home_slash`), so
        // no other thread can observe or clobber it while this guard is held.
        let _guard = crate::config::HOME_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let fake_home = tempfile::tempdir().expect("tempdir");
        let tilde_path_for = |real: &std::path::Path| -> String {
            let file_name = real.file_name().expect("font path has a file name");
            std::fs::copy(real, fake_home.path().join(file_name))
                .expect("copy font into fake HOME");
            format!("~/{}", file_name.to_string_lossy())
        };
        let first_tilde = tilde_path_for(&first_font);
        let second_tilde = tilde_path_for(&second_font);

        unsafe { std::env::set_var("HOME", fake_home.path()) };

        let mut ctx = RenderContext::default();
        super::rebuild_font_context(
            &mut ctx,
            &FontConfig {
                primary_path: Some(first_tilde),
                ..Default::default()
            },
        );
        let first_ink = ink_of(&ctx.fonts, "ABC", 400);

        super::rebuild_font_context(
            &mut ctx,
            &FontConfig {
                primary_path: Some(second_tilde),
                ..Default::default()
            },
        );
        let second_ink = ink_of(&ctx.fonts, "ABC", 400);

        assert!(first_ink > 0, "first ~/-path font should map sans-serif");
        assert_ne!(
            first_ink, second_ink,
            "rebuilding with a different ~/-path font should remap sans-serif, \
             which only happens if primary_path's tilde was expanded"
        );
    }

    #[test]
    fn reload_font_config_updates_global_ctx_sans_serif_mapping() {
        let sans_path = fc_match_path("sans-serif");
        let mono_path = fc_match_path("monospace");

        let (first_path, second_path) = match (sans_path, mono_path) {
            (Some(s), Some(m)) if s != m => (s, m),
            _ => {
                eprintln!("SKIP: could not resolve two distinct font paths via fc-match");
                return;
            }
        };

        init_global_ctx(FontConfig {
            primary: None,
            emoji: None,
            primary_path: Some(first_path.to_string_lossy().to_string()),
            symbol_path: None,
            extra: Vec::new(),
            files_only: false,
        });

        let first_ink = super::with_global_ctx(|ctx| ink_of(&ctx.fonts, "ABC", 400));
        if first_ink == 0 {
            eprintln!("SKIP: first font not mapped");
            return;
        }

        super::reload_font_config(FontConfig {
            primary: None,
            emoji: None,
            primary_path: Some(second_path.to_string_lossy().to_string()),
            symbol_path: None,
            extra: Vec::new(),
            files_only: false,
        });

        let second_ink = super::with_global_ctx(|ctx| ink_of(&ctx.fonts, "ABC", 400));
        assert!(second_ink > 0);
        assert_ne!(first_ink, second_ink);
    }

    /// The old form of this test counted families in the collection to prove we
    /// had not accidentally loaded everything. takumi no longer exposes that, but
    /// `FontLoad` reports the same fact directly: `Targeted` means the fontconfig
    /// path ran and `register_system_fonts` was never reached.
    #[test]
    fn load_targeted_fonts_stays_targeted_and_maps_sans_serif() {
        let mut fonts = Fonts::default();
        let load = super::load_targeted_fonts(&mut fonts);

        if load == super::FontLoad::SystemFallback {
            // Without fontconfig — macOS, a bare container — registering every
            // system font is the documented fallback, not a failure.
            assert!(
                ink_of(&fonts, "ABC", 400) > 0,
                "the system-font fallback must leave a usable font set"
            );
            return;
        }

        assert_eq!(load, super::FontLoad::Targeted);
        assert!(
            ink_of(&fonts, "ABC", 400) > 0,
            "load_targeted_fonts must map the sans-serif generic to a real font"
        );
    }

    #[test]
    fn bench_system_fonts_vs_minimal() {
        use crate::layout::parse_layout;
        use std::time::Instant;
        use takumi::prelude::{RenderOptions, Viewport};
        use takumi::render;

        fn fc_match(pattern: &str) -> Option<std::path::PathBuf> {
            let out = std::process::Command::new("fc-match")
                .args(["--format", "%{file}", pattern])
                .output()
                .ok()?;
            let s = String::from_utf8(out.stdout).ok()?;
            let p = std::path::PathBuf::from(s.trim());
            p.exists().then_some(p)
        }

        let (sans, mono, emoji) = match (
            fc_match("sans-serif"),
            fc_match("monospace"),
            fc_match("emoji"),
        ) {
            (Some(s), Some(m), Some(e)) => (s, m, e),
            _ => {
                eprintln!("SKIP: could not resolve font paths via fc-match");
                return;
            }
        };

        // Realistic bar scene: Latin + digits + emoji (stresses fallback path)
        let content = serde_json::json!({
            "type": "div",
            "style": { "flexDirection": "column", "width": 364, "height": 2159 },
            "children": [
                "Mon 5  09:42",
                "main  fix/issue-113",
                "👋  🎉  ✅  🔵  🔴",
                "CPU 42%  MEM 8.1G",
            ]
        });
        let node = parse_layout(&content).expect("parse");

        const N: usize = 30;

        let render_once = |fonts: &Fonts| -> u128 {
            let opts = RenderOptions::builder()
                .fonts(fonts)
                .viewport(Viewport::new((Some(364), Some(2159))))
                .node(node.clone())
                .build();
            let t = Instant::now();
            let _ = render(opts).expect("render");
            t.elapsed().as_micros()
        };

        // --- baseline: every system font ---
        // Registration cost matters on its own here: this is the no-fontconfig
        // startup path, and it reads every font file's bytes.
        let mut fonts_sys = Fonts::default();
        let t = Instant::now();
        super::register_system_fonts(&mut fonts_sys);
        eprintln!("\nregister_system_fonts: {}µs", t.elapsed().as_micros());
        let _ = render_once(&fonts_sys); // warm-up
        let mut times_sys: Vec<u128> = (0..N).map(|_| render_once(&fonts_sys)).collect();
        times_sys.sort_unstable();

        // --- candidate: minimal curated fonts ---
        let mut fonts_min = Fonts::default();
        for path in [&sans, &mono, &emoji] {
            super::register_files(&mut fonts_min, std::slice::from_ref(path), None);
        }
        let _ = render_once(&fonts_min); // warm-up
        let mut times_min: Vec<u128> = (0..N).map(|_| render_once(&fonts_min)).collect();
        times_min.sort_unstable();

        let p50 = |v: &[u128]| v[v.len() / 2];
        let p95 = |v: &[u128]| v[v.len() * 95 / 100];
        let p99 = |v: &[u128]| v[v.len() * 99 / 100];

        eprintln!("\n=== system fonts ===");
        eprintln!(
            "  p50={:>6}µs  p95={:>6}µs  p99={:>6}µs",
            p50(&times_sys),
            p95(&times_sys),
            p99(&times_sys)
        );
        eprintln!("=== minimal fonts (3 families)  ===");
        eprintln!(
            "  p50={:>6}µs  p95={:>6}µs  p99={:>6}µs",
            p50(&times_min),
            p95(&times_min),
            p99(&times_min)
        );
        eprintln!(
            "speedup p50: {:.1}×",
            times_sys[N / 2] as f64 / times_min[N / 2].max(1) as f64
        );
    }

    #[test]
    fn a_frame_is_the_rgba_pixels_with_red_and_blue_swapped_and_no_alpha() {
        let mut pixels = vec![1, 2, 3, 4, 0xff, 0x80, 0x01, 0xff];
        super::rgba_to_bgrx(&mut pixels);
        assert_eq!(pixels, [3, 2, 1, 0, 0x01, 0x80, 0xff, 0]);
    }

    /// A file its owner can overwrite must not be mapped: cutting it short would
    /// kill tauler with SIGBUS.
    #[test]
    fn a_font_file_others_can_change_is_read_not_mapped() {
        use std::os::unix::fs::PermissionsExt;
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"font").unwrap();
        let mode = std::fs::Permissions::from_mode(0o666);
        std::fs::set_permissions(file.path(), mode).unwrap();
        assert!(matches!(
            super::FontFile::open(file.path()).unwrap(),
            super::FontFile::Read(_)
        ));
    }

    // -----------------------------------------------------------------------
    // Layout images
    // -----------------------------------------------------------------------

    /// Preload a layout holding one `<img src>` twice, as two ticks would, and
    /// check that no image was stored for it.
    fn preload_unloadable_image_twice(src: &str) {
        let layout = serde_json::json!({
            "type": "div",
            "children": [{"type": "img", "src": src}]
        });
        let mut global = RenderContext::default();

        super::preload_layout_images_impl(&layout, &mut global);
        super::preload_layout_images_impl(&layout, &mut global);

        assert!(!global.images.contains_key(src));
    }

    /// Exactly one warning names `src`, and it says `message`.
    fn warned_once(lines: &[&str], src: &str, message: &str) -> Result<(), String> {
        let warnings: Vec<_> = lines
            .iter()
            .filter(|line| line.contains("WARN") && line.contains(src))
            .collect();
        match warnings.as_slice() {
            [line] if line.contains(message) => Ok(()),
            _ => Err(format!(
                "expected one warning naming {src} and saying {message:?}, got {warnings:?}"
            )),
        }
    }

    /// Preloading runs every tick, so a missing file is reported once, not per tick.
    #[test]
    #[tracing_test::traced_test]
    fn a_missing_image_file_warns_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.png");
        let src = path.to_str().unwrap();

        preload_unloadable_image_twice(src);

        logs_assert(|lines: &[&str]| warned_once(lines, src, "image file not found"));
    }

    /// The file is there, so the warning has to say what is wrong with it: the
    /// format by name when it is a known one, otherwise that decoding failed.
    #[test]
    #[tracing_test::traced_test]
    fn an_undecodable_image_file_warns_once_with_the_reason() {
        let cases: [(&str, &[u8], &str); 3] = [
            (
                "photo.avif",
                b"\0\0\0\x20ftypavif\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
                "tauler cannot decode AVIF images",
            ),
            (
                "photo.bmp",
                b"BM\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
                "tauler cannot decode BMP images",
            ),
            ("photo.png", b"not an image", "could not decode image file"),
        ];
        let dir = tempfile::tempdir().unwrap();

        for (name, bytes, message) in cases {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let src = path.to_str().unwrap();

            preload_unloadable_image_twice(src);

            logs_assert(|lines: &[&str]| warned_once(lines, src, message));
        }
    }

    /// A `size`×`size` PNG.
    fn png(size: u32) -> Vec<u8> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_fn(size, size, |x, y| {
            image::Rgba([(x * y) as u8, (x * 4) as u8, (y * 4) as u8, 255])
        })
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
        png.into_inner()
    }

    /// The first half of a `size`×`size` PNG: an intact header, incomplete pixels.
    fn cut_off_png(size: u32) -> Vec<u8> {
        let mut png = png(size);
        png.truncate(png.len() / 2);
        png
    }

    /// `png` as a percent-encoded `data:` URI, which needs no quotes in a CSS `url()`.
    fn png_data_uri(png: &[u8]) -> String {
        let bytes: String = png.iter().map(|byte| format!("%{byte:02X}")).collect();
        format!("data:image/png,{bytes}")
    }

    /// The header of a cut-off file is intact, so only decoding the pixels finds it.
    #[test]
    #[tracing_test::traced_test]
    fn a_cut_off_image_file_warns_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cut-off.png");
        std::fs::write(&path, cut_off_png(64)).unwrap();
        let src = path.to_str().unwrap();

        preload_unloadable_image_twice(src);

        logs_assert(|lines: &[&str]| warned_once(lines, src, "could not decode image file"));
    }

    /// Decoding a large file is too slow to repeat every tick, so a broken one is
    /// left alone until it changes on disk.
    #[test]
    fn a_cut_off_image_file_is_retried_only_once_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cut-off.png");
        let src = path.to_str().unwrap();
        let layout = serde_json::json!({"type": "img", "src": src});
        let mut global = RenderContext::default();

        std::fs::write(&path, cut_off_png(64)).unwrap();
        super::preload_layout_images_impl(&layout, &mut global);
        assert_eq!(
            super::unloaded_images(&layout, &global),
            Vec::<&str>::new(),
            "an unchanged broken file is listed again"
        );

        std::fs::write(&path, png(64)).unwrap();
        super::preload_layout_images_impl(&layout, &mut global);
        assert!(
            global.images.contains_key(src),
            "the fixed file is not loaded"
        );
    }

    /// An embedded image is not preloaded, so a cut-off one is only found while
    /// drawing. It must not take the rest of the frame down with it.
    #[tracing_test::traced_test] // before rstest, which would keep `logs_assert` out of the body
    #[rstest::rstest]
    #[case::img_src("img_src", 64, |uri| serde_json::json!({
        "type": "img",
        "src": uri,
        "style": {"width": 24, "height": 24}
    }))]
    #[case::css_background("css_background", 48, |uri| serde_json::json!({
        "type": "div",
        "style": {"width": 24, "height": 24, "backgroundImage": format!("url({uri})")}
    }))]
    fn a_cut_off_embedded_image_draws_nothing_and_warns_once(
        #[case] place: &str,
        #[case] size: u32,
        #[case] element: fn(String) -> serde_json::Value,
    ) {
        // Both cases log under the test's name, so a span tells their lines apart.
        let _case = tracing::info_span!("case", place).entered();
        init_global_ctx(FontConfig::default());
        let layout = serde_json::json!({
            "type": "div",
            "style": {"display": "flex"},
            "children": [
                element(png_data_uri(&cut_off_png(size))),
                {
                    "type": "div",
                    "style": {"width": 24, "height": 24, "backgroundColor": "rgb(255, 0, 0)"}
                }
            ]
        });

        let first = super::render_frame(&layout, 48, 48, 1.0);
        let second = super::render_frame(&layout, 48, 48, 1.0);

        for frame in [&first, &second] {
            let pixels = frame.as_chunks::<4>().0;
            let red = pixels.iter().filter(|px| px[..3] == [0, 0, 255]).count();
            let blank = pixels.iter().filter(|px| px[..3] == [0, 0, 0]).count();
            assert_eq!((red, blank), (24 * 24, 48 * 48 - 24 * 24));
        }
        assert!(first == second, "the two frames differ");
        logs_assert(|lines: &[&str]| warned_once(lines, place, "could not decode embedded image"));
    }

    /// A surface that cannot be drawn at all is left blank rather than ending tauler.
    #[tracing_test::traced_test] // before rstest, which would keep `logs_assert` out of the body
    #[rstest::rstest]
    #[case::escaped_css("escaped_css", 48, |bytes| serde_json::json!({
        "backgroundImage": format!(r"url(data\:image/png,{bytes})")
    }))]
    #[case::bracket_in_css("bracket_in_css", 48, |bytes| serde_json::json!({
        "backgroundImage": format!(r#"url("data:image/png;name=a(1).png,{bytes}")"#)
    }))]
    #[case::no_width("no_width", 0, |_| serde_json::json!({"backgroundColor": "rgb(255, 0, 0)"}))]
    fn a_surface_that_cannot_be_drawn_is_left_blank(
        #[case] name: &str,
        #[case] width: u32,
        #[case] background: fn(String) -> serde_json::Value,
    ) {
        // Every case logs under the test's name, so a span tells their lines apart.
        let _case = tracing::info_span!("case", name).entered();
        init_global_ctx(FontConfig::default());
        let uri = png_data_uri(&cut_off_png(48));
        let mut style = background(uri.replace("data:image/png,", ""));
        style["width"] = "100%".into();
        style["height"] = "100%".into();
        let layout = serde_json::json!({"type": "div", "style": style});

        let frame = super::render_frame(&layout, width, 48, 1.0);

        assert!(
            *frame == vec![0u8; width as usize * 48 * 4],
            "the frame is not blank"
        );
        logs_assert(|lines: &[&str]| {
            lines
                .iter()
                .any(|line| {
                    line.contains("ERROR") && line.contains(name) && line.contains("could not draw")
                })
                .then_some(())
                .ok_or_else(|| format!("no error for {name}"))
        });
    }
}
