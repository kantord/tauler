//! The desktop pixels behind a panel, so `backdrop-filter` has something to filter.
//!
//! Each panel is rasterized into its own isolated buffer, so by default there is
//! literally nothing behind it — `backdrop-blur` would blur transparent black.
//! This module closes that gap: when a `<wallpaper>` is rendered, its frame is
//! recorded here; when a panel on the same Screen is rendered, the slice of
//! wallpaper it covers is handed to that render as the `root-bg` image, which the
//! layout references as `<img src="tauler:root-bg">`.
//!
//! A wallpaper's frame is tens of megabytes at 4K, so nothing here keeps one alive:
//! the registry holds a `Weak`. A panel that names `tauler:root-bg`
//! ([`names_root_bg`]) keeps only the crop it shows. A new crop comes from the first
//! of these that works ([`crop_or_fetch`]):
//!
//! 1. The frame, if something else keeps it. The Wayland and macOS backends keep the
//!    frame they show, and the render worker's cache may keep it too.
//! 2. The display. X11 copies the pixels to the server and drops the frame, so the
//!    part behind the panel is read back from there.
//! 3. The wallpaper, drawn again. It is the same picture, so it keeps its generation
//!    and the panels already over it are not repainted.
//!
//! Every wallpaper frame is recorded, whether or not a panel shows it. So a wallpaper
//! that changed while a popup was closed is not shown stale when it opens.
//!
//! The crop is *returned*, not installed into a global: `root-bg` is a single
//! key, so a module that installed it would make every render depend on which
//! surface rendered last. [`crop_for`] hands the caller a value and
//! [`crate::render`] binds it for exactly one rasterization.
//!
//! The presenter thread paints the wallpaper asynchronously, so reading the display
//! from this side could return the previous picture. The read is therefore a command
//! in the presenter's own queue
//! ([`ReadWallpaper`](crate::presentation::SurfaceCommand::ReadWallpaper)), applied
//! after every paint sent before it. Only the area of a recorded wallpaper is read, so
//! a wallpaper set by another program (feh, xwallpaper) is not visible here; only
//! tauler's own `<wallpaper>` nodes are.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock, Weak};

use serde_json::Value;
use takumi::prelude::ImageSource;
use takumi_core::resources::image_buffer::ImageBuffer;

use crate::layout::{surface_origin, Rect, SurfaceKind, SurfaceSpec};

/// The image key a layout uses to reach its backdrop: `<img src="tauler:root-bg">`.
pub const ROOT_BG_KEY: &str = crate::scheme::ROOT_BG;

const RGBA_BYTES: usize = 4;

/// The slice of wallpaper behind one surface, ready to render against.
#[derive(Clone)]
pub struct Backdrop {
    /// Which wallpaper frame this came from. Bumped on every wallpaper render,
    /// so it distinguishes "same panel, wallpaper moved underneath".
    pub generation: u64,
    /// Where the crop was taken from. Two panels over one wallpaper differ only
    /// here, so it must be part of any cache key that covers the backdrop.
    pub rect: Rect,
    pub image: ImageSource,
}

/// The latest picture of a wallpaper, for panels over it to sample.
#[derive(Clone)]
struct Wallpaper {
    /// What was drawn, so it can be drawn again.
    spec: Arc<SurfaceSpec>,
    rect: Rect,
    /// The frame's BGRX pixels, for as long as anything keeps them.
    bgrx: Weak<Vec<u8>>,
    generation: u64,
}

fn registry() -> &'static RwLock<HashMap<String, Wallpaper>> {
    static REGISTRY: OnceLock<RwLock<HashMap<String, Wallpaper>>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Monotonic counter. Panels fold it into their render cache key, so a wallpaper
/// change re-renders them even though their own content JSON is unchanged.
fn next_generation() -> u64 {
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// Copy the `dst_w × dst_h` window at `(off_x, off_y)` out of a BGRX image,
/// converting to opaque RGBA as it goes.
///
/// Cropping and converting in one pass means the wallpaper's own frame is enough,
/// with no second, RGBA copy of it — worth 32 MB at 4K.
///
/// Areas outside the source read as transparent, so a panel hanging off the edge
/// of its wallpaper degrades to "no backdrop there" instead of panicking.
pub fn crop_bgrx_to_rgba(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    off_x: i32,
    off_y: i32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    let mut dst = vec![0u8; (dst_w * dst_h) as usize * RGBA_BYTES];
    for row in 0..dst_h {
        let sy = off_y + row as i32;
        if sy < 0 || sy >= src_h as i32 {
            continue;
        }
        for col in 0..dst_w {
            let sx = off_x + col as i32;
            if sx < 0 || sx >= src_w as i32 {
                continue;
            }
            let s = ((sy as u32 * src_w + sx as u32) as usize) * RGBA_BYTES;
            let d = ((row * dst_w + col) as usize) * RGBA_BYTES;
            dst[d..d + RGBA_BYTES].copy_from_slice(&[src[s + 2], src[s + 1], src[s], 0xFF]);
        }
    }
    dst
}

/// Whether `content` shows the wallpaper: any string in it, such as an `<img>`
/// `src` or a `url()` in a style, contains [`ROOT_BG_KEY`].
pub fn names_root_bg(content: &Value) -> bool {
    match content {
        Value::String(s) => s.contains(ROOT_BG_KEY),
        Value::Array(items) => items.iter().any(names_root_bg),
        Value::Object(map) => map.values().any(names_root_bg),
        _ => false,
    }
}

/// Record the frame just drawn for the wallpaper `spec`, under a new generation.
///
/// This replaces any earlier frame and does not keep the new one alive.
pub fn record_wallpaper(spec: &SurfaceSpec, bgrx: &Arc<Vec<u8>>, width: u32, height: u32) {
    let Some(output) = spec.output.clone() else {
        return;
    };
    let wallpaper = Wallpaper {
        spec: Arc::new(spec.clone()),
        rect: Rect {
            x: spec.x as i16,
            y: spec.y as i16,
            width,
            height,
        },
        bgrx: Arc::downgrade(bgrx),
        generation: next_generation(),
    };
    registry().write().unwrap().insert(output, wallpaper);
}

/// The generation of the wallpaper `spec` shows, or 0 if it shows none: there is
/// none behind it, or its content does not name [`ROOT_BG_KEY`].
///
/// No cropping, no decode, and the content is searched only when there is a
/// wallpaper to show. The reconciler calls this on every panel every tick to answer
/// "did the wallpaper move under a panel whose own content is unchanged?", which the
/// spec diff cannot see.
pub fn generation_for(spec: &SurfaceSpec) -> u64 {
    if spec.kind == SurfaceKind::Wallpaper {
        return 0;
    }
    let Some(output) = spec.output.as_deref() else {
        return 0;
    };
    let generation = registry().read().unwrap().get(output).map(|w| w.generation);
    generation
        .filter(|_| names_root_bg(&spec.content))
        .unwrap_or(0)
}

/// [`crop_or_fetch`] for a caller that keeps the wallpaper's frame alive itself.
pub fn crop_for(spec: &SurfaceSpec, phys: (u32, u32)) -> Option<Backdrop> {
    crop_or_fetch(spec, phys, |_, _| None, |_| None)
}

/// The slice of wallpaper that `spec` covers and shows.
///
/// If the wallpaper's frame is gone, `read` is asked for part of it: the output, and
/// the region in physical pixels from the wallpaper's top left. It answers in tightly
/// packed BGRX. If it cannot, `redraw` draws the given wallpaper again. Neither is
/// called for a slice that is already kept, or that lies entirely off the wallpaper.
/// No lock is held while they run.
///
/// `None` means this surface shows no wallpaper — it is a wallpaper itself (which
/// samples nothing), it has no resolved Screen, its content does not name
/// [`ROOT_BG_KEY`], or there is no wallpaper on its Screen. A crop kept for the
/// surface is then dropped. Callers must treat `None` as "no `root-bg` at all"
/// rather than "leave whatever was there", or a panel on a bare Screen shows
/// the previous panel's pixels.
pub fn crop_or_fetch(
    spec: &SurfaceSpec,
    phys: (u32, u32),
    read: impl FnOnce(&str, Rect) -> Option<Vec<u8>>,
    redraw: impl FnOnce(&SurfaceSpec) -> Option<Arc<Vec<u8>>>,
) -> Option<Backdrop> {
    let backdrop = shown_crop(spec, phys, read, redraw);
    if backdrop.is_none() {
        crops().write().unwrap().remove(&spec.id);
    }
    backdrop
}

fn shown_crop(
    spec: &SurfaceSpec,
    phys: (u32, u32),
    read: impl FnOnce(&str, Rect) -> Option<Vec<u8>>,
    redraw: impl FnOnce(&SurfaceSpec) -> Option<Arc<Vec<u8>>>,
) -> Option<Backdrop> {
    if spec.kind == SurfaceKind::Wallpaper || !names_root_bg(&spec.content) {
        return None;
    }
    let output = spec.output.as_deref()?;
    // A clone, so the lock is not held while the pixels are fetched.
    let wallpaper = registry().read().unwrap().get(output)?.clone();
    let generation = wallpaper.generation;
    // The wallpaper spans its whole Screen, so its rect *is* the Screen's rect —
    // enough to place an anchored panel without consulting the output map.
    let (x, y) = surface_origin(spec, phys, wallpaper.rect);
    let rect = Rect {
        x,
        y,
        width: phys.0,
        height: phys.1,
    };

    // The crop only changes when the wallpaper or the panel's rect does, so keep the
    // decoded image rather than fetch and convert the pixels on every render,
    // including the cache hits that are supposed to cost nothing. `ImageSource` is
    // Arc-backed, so a cached one costs a refcount bump.
    let image = match cached_crop(&spec.id, generation, rect) {
        Some(image) => image,
        None => {
            let slice = slice_of(&wallpaper, output, rect, read, redraw)?;
            let image = decode_rgba(slice, phys.0, phys.1)?;
            remember_crop(&spec.id, generation, rect, image.clone());
            image
        }
    };
    Some(Backdrop {
        generation,
        rect,
        image,
    })
}

/// The RGBA pixels of `wallpaper` under `rect`, transparent where it does not reach.
fn slice_of(
    wallpaper: &Wallpaper,
    output: &str,
    rect: Rect,
    read: impl FnOnce(&str, Rect) -> Option<Vec<u8>>,
    redraw: impl FnOnce(&SurfaceSpec) -> Option<Arc<Vec<u8>>>,
) -> Option<Vec<u8>> {
    let wall = wallpaper.rect;
    // `rect` cut out of `src`, whose own place on the root screen is `at`.
    let crop = |src: &[u8], at: Rect| {
        crop_bgrx_to_rgba(
            src,
            at.width,
            at.height,
            i32::from(rect.x) - i32::from(at.x),
            i32::from(rect.y) - i32::from(at.y),
            rect.width,
            rect.height,
        )
    };

    let Some(visible) = rect.intersection(wall) else {
        return Some(vec![0; (rect.width * rect.height) as usize * RGBA_BYTES]);
    };
    if let Some(frame) = wallpaper.bgrx.upgrade() {
        return Some(crop(&frame, wall));
    }
    let region = Rect {
        x: (i32::from(visible.x) - i32::from(wall.x)) as i16,
        y: (i32::from(visible.y) - i32::from(wall.y)) as i16,
        ..visible
    };
    let bytes = (region.width * region.height) as usize * RGBA_BYTES;
    if let Some(pixels) = read(output, region).filter(|p| p.len() == bytes) {
        return Some(crop(&pixels, visible));
    }
    let frame = redraw(&wallpaper.spec)?;
    remember_frame(output, wallpaper.generation, &frame);
    Some(crop(&frame, wall))
}

/// Point the record of `generation` at `frame`, the same picture drawn again, so
/// other panels can sample it for as long as something keeps it.
fn remember_frame(output: &str, generation: u64, frame: &Arc<Vec<u8>>) {
    if let Some(wallpaper) = registry().write().unwrap().get_mut(output) {
        if wallpaper.generation == generation {
            wallpaper.bgrx = Arc::downgrade(frame);
        }
    }
}

/// Drop everything kept for a surface that has gone away, including the record of a
/// wallpaper, unless another wallpaper has taken its place on that output.
///
/// Both maps are keyed by ids that live as long as the layout names them, so
/// without this a session that cycles through panels grows a crop per panel and
/// never gives one back.
pub fn forget(spec: &SurfaceSpec) {
    crops().write().unwrap().remove(&spec.id);
    if spec.kind == SurfaceKind::Wallpaper {
        if let Some(output) = spec.output.as_deref() {
            let mut guard = registry().write().unwrap();
            if guard.get(output).is_some_and(|w| w.spec.id == spec.id) {
                guard.remove(output);
            }
        }
    }
}

type CropKey = (u64, Rect);

fn crops() -> &'static RwLock<HashMap<String, (CropKey, ImageSource)>> {
    static CROPS: OnceLock<RwLock<HashMap<String, (CropKey, ImageSource)>>> = OnceLock::new();
    CROPS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn cached_crop(id: &str, generation: u64, rect: Rect) -> Option<ImageSource> {
    let guard = crops().read().unwrap();
    let (key, image) = guard.get(id)?;
    (*key == (generation, rect)).then(|| image.clone())
}

fn remember_crop(id: &str, generation: u64, rect: Rect, image: ImageSource) {
    crops()
        .write()
        .unwrap()
        .insert(id.to_string(), ((generation, rect), image));
}

/// Decode an RGBA buffer into a takumi image source.
fn decode_rgba(rgba: Vec<u8>, width: u32, height: u32) -> Option<ImageSource> {
    ImageBuffer::from_rgba_bytes(rgba, width, height).map(ImageSource::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3x2 BGRX image where each pixel's *red* channel encodes its index.
    /// Red is byte 2 in BGRX, so a crop that forgets to swizzle reads zeros.
    fn src() -> Vec<u8> {
        (0u8..6).flat_map(|i| [0, 0, i, 0]).collect()
    }

    #[test]
    fn crop_takes_the_window_at_the_given_offset() {
        // Bottom-right 2x1 of a 3x2 image is indices 4,5.
        let out = crop_bgrx_to_rgba(&src(), 3, 2, 1, 1, 2, 1);
        assert_eq!(out[0], 4, "first cropped pixel");
        assert_eq!(out[4], 5, "second cropped pixel");
    }

    #[test]
    fn crop_at_the_origin_covers_the_whole_source_and_swizzles_to_rgba() {
        let out = crop_bgrx_to_rgba(&src(), 3, 2, 0, 0, 3, 2);
        let expected: Vec<u8> = (0u8..6).flat_map(|i| [i, 0, 0, 0xFF]).collect();
        assert_eq!(out, expected);
    }

    #[test]
    fn crop_past_the_edge_reads_as_transparent_rather_than_panicking() {
        // Entirely off the right edge.
        let out = crop_bgrx_to_rgba(&src(), 3, 2, 5, 0, 2, 1);
        assert!(
            out.iter().all(|b| *b == 0),
            "out-of-bounds area must be transparent, got {out:?}"
        );
    }

    #[test]
    fn crop_partially_past_the_edge_keeps_the_overlapping_pixels() {
        // Starts at the last column, so one real pixel then one off-edge.
        let out = crop_bgrx_to_rgba(&src(), 3, 2, 2, 0, 2, 1);
        assert_eq!(out[0], 2, "the overlapping pixel is kept");
        assert_eq!(&out[4..8], &[0, 0, 0, 0], "the rest is transparent");
    }

    #[test]
    fn crop_swaps_channels_and_forces_opacity() {
        // One BGRX pixel: B=1, G=2, R=3 -> RGBA 3,2,1,255.
        assert_eq!(
            crop_bgrx_to_rgba(&[1, 2, 3, 0], 1, 1, 0, 0, 1, 1),
            vec![3, 2, 1, 0xFF]
        );
    }
}
