use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use notify::Watcher;
use tauler::config::TaulerConfig;
use tauler::data::data_loop::{
    BuiltInSource, DataLoopHandle, ProcessIdentity, ProcessSpec, Resource, StreamSource,
};
use tauler::hit_test::hit_test;
use tauler::layout::OutputInfo;
use tauler::managed_set::{Lifecycle, OptativeSet, Reconcile};
use tauler::outbox::{Answered, Outbox};
#[cfg(not(target_os = "macos"))]
use tauler::ping::Ping;
use tauler::pointer::{read_handler, Capture, Handler};
#[cfg(not(target_os = "macos"))]
use tauler::presentation::PresentationThread;
// Only the constructors that spawn a presenter thread build one of these, and
// macOS has none: there the presenter owns the main thread and makes its own.
#[cfg(not(target_os = "macos"))]
use tauler::presentation::PresenterEvents;
use tauler::presentation::{
    CommandSender, PointerEvent, PointerPhase, PresenterEvent, SurfaceCommand,
};
use tauler::surface::{SurfaceOutputs, SurfaceSets};
use tauler::theme::resolver::resolve_theme_tokens;
use tauler::theme::{Theme, ThemeMode};
use tauler::trace::Trace;
#[cfg(target_os = "linux")]
use tauler::windowing::wayland::WaylandDisplayServer;
#[cfg(not(target_os = "macos"))]
use tauler::x11::panel::PanelContext;

#[cfg(target_os = "linux")]
use crate::presenter::wayland::run_wayland_presenter_thread;
#[cfg(not(target_os = "macos"))]
use crate::presenter::x11::run_x11_presenter_thread;

pub(crate) type ModuleEventTxs =
    Arc<std::sync::Mutex<HashMap<String, mpsc::Sender<serde_json::Value>>>>;
pub(crate) type SharedWatcher = Arc<std::sync::Mutex<notify::RecommendedWatcher>>;
/// Paths whose change should trigger a layout reload, beyond the fixed
/// top-level `layout.op.mdx`/`layout.jsx`/`config.yaml` set `main.rs`'s watcher
/// callback checks directly — imported `.jsx` components and the active theme
/// file. Read by that callback on every filesystem event; written by
/// `WatchedPath`'s `Lifecycle` impl as imports/theme paths are reconciled.
pub(crate) type InterestingPaths =
    Arc<std::sync::Mutex<std::collections::HashSet<std::path::PathBuf>>>;

/// Bundles the two pieces `WatchedPath` needs: something to register OS
/// watches on, and the shared set `main.rs`'s watcher callback consults to
/// decide whether a changed path should trigger a reload.
#[derive(Clone)]
struct WatchCtx {
    watcher: SharedWatcher,
    interesting: InterestingPaths,
}

struct WatchedPath(std::path::PathBuf);

impl std::fmt::Display for WatchedPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

/// Watches `path`'s *parent directory*, not `path` itself, and records `path`
/// in `ctx.interesting` so `main.rs`'s watcher callback treats its changes as
/// reload-worthy.
///
/// A direct watch on the file's own path breaks silently the moment anything
/// replaces it via the common atomic-write pattern (write a temp file, rename
/// over the original — what `chezmoi apply` and most editors do): the watch is
/// bound to the inode, rename swaps the inode, and the old watch is now bound
/// to nothing. The directory's inode never changes underneath it, so watching
/// it survives every replacement of the files inside — the same trick
/// `setup_file_watchers` in `main.rs` already uses for the top-level layout
/// files, extended here to cover imports and the theme file too.
///
/// The directory is canonicalized before watching and the recorded path is
/// rebuilt from it. FSEvents (macOS) reports real paths, so a path under a
/// symlinked ancestor (`/var` -> `/private/var`, a dotfiles-linked config dir)
/// would never equal a reported one. Only the directory is canonicalized, since
/// `path` itself may not exist yet. Returns the recorded path; `exit` must
/// remove that exact entry.
fn watch_parent_dir(
    path: &std::path::Path,
    ctx: &mut WatchCtx,
) -> Result<std::path::PathBuf, notify::Error> {
    let dir = path.parent().unwrap_or(path);
    let canonical_dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    ctx.watcher
        .lock()
        .unwrap()
        .watch(&canonical_dir, notify::RecursiveMode::NonRecursive)?;
    let recorded = match path.file_name() {
        Some(name) => canonical_dir.join(name),
        None => canonical_dir,
    };
    ctx.interesting.lock().unwrap().insert(recorded.clone());
    Ok(recorded)
}

impl Lifecycle for WatchedPath {
    type Key = std::path::PathBuf;
    type State = std::path::PathBuf;
    type Context = WatchCtx;
    type Output = ();
    type Error = notify::Error;

    fn key(&self) -> std::path::PathBuf {
        self.0.clone()
    }

    fn display_name(&self) -> String {
        self.0.display().to_string()
    }

    fn enter(self, ctx: &mut WatchCtx, _: &mut ()) -> Result<std::path::PathBuf, notify::Error> {
        watch_parent_dir(&self.0, ctx)
    }

    fn reconcile_self(
        self,
        _: &mut std::path::PathBuf,
        _: &mut WatchCtx,
        _: &mut (),
    ) -> Result<(), notify::Error> {
        Ok(())
    }

    fn exit(
        state: std::path::PathBuf,
        ctx: &mut WatchCtx,
        _: &mut (),
    ) -> Result<(), notify::Error> {
        ctx.interesting.lock().unwrap().remove(&state);
        // The directory watch itself is deliberately left in place: another
        // watched path may still live in the same directory, `watch()` is
        // idempotent to call again for a still-desired sibling, and an unused
        // leftover directory watch costs one fd, not a correctness problem.
        Ok(())
    }
}

fn log_lifecycle_errors<K: std::fmt::Debug, E: std::fmt::Debug>(
    errors: tauler::managed_set::ReconcileErrors<K, E>,
) {
    for (key, err) in errors {
        tracing::error!(key = ?key, error = ?err, "lifecycle error");
    }
}

fn theme_file_watch_desired(path: Option<std::path::PathBuf>) -> Vec<WatchedPath> {
    match path {
        Some(p) => vec![WatchedPath(p)],
        None => vec![],
    }
}

fn make_builtin(key: &str) -> Option<BuiltInSource> {
    use tauler::x11::outputs::outputs_thread;
    match key {
        tauler::scheme::OUTPUTS => Some(BuiltInSource {
            key: key.to_string(),
            func: outputs_thread,
        }),
        _ => None,
    }
}

pub(crate) fn stream_calls_to_specs(calls: &[(String, Option<String>)]) -> Vec<StreamSource> {
    calls
        .iter()
        .map(|(bin, script)| {
            if let Some(builtin) = make_builtin(bin) {
                return StreamSource::BuiltIn(builtin);
            }
            let args = match script {
                Some(content) => vec![Resource::File {
                    content: content.clone(),
                }],
                None => vec![],
            };
            StreamSource::Process(ProcessSpec {
                identity: ProcessIdentity {
                    bin: bin.clone(),
                    key: format!("{}:{}", bin, script.as_deref().unwrap_or("")),
                },
                args,
                env: std::collections::BTreeMap::new(),
                current_dir: None,
                props: None,
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn apply_eval_result(
    out: &tauler::jsx::EvalOutput,
    dpr: f32,
    primary_output_name: &str,
    output_map: &HashMap<String, OutputInfo>,
    handle: &DataLoopHandle,
    surface_set: &mut SurfaceSets,
    outputs: &mut SurfaceOutputs,
    mod_init_fn: &dyn Fn() -> serde_json::Value,
    trace: Option<Trace>,
) -> bool {
    let mut specs = match tauler::parse_root_node(&out.layout) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(error = %e, "root node parse error");
            return false;
        }
    };
    // Panels whose Screen isn't in the map don't exist yet — skip them silently.
    // "output not specified" means the primary Screen; same rule applies.
    specs.retain(|spec| {
        let name = spec.output.as_deref().unwrap_or(primary_output_name);
        output_map.contains_key(name)
    });
    for spec in &mut specs {
        let name = spec
            .output
            .as_deref()
            .unwrap_or(primary_output_name)
            .to_string();
        let out = output_map.get(&name);
        // An implicit Screen (no `output` prop) means the primary one, and the
        // spec's declared size came from JS layout math run against
        // `ctx.screen_width` — which is `dpr`-based (Xft.dpi/96 on X11), not
        // the primary Screen's own RandR-mm density. Using that RandR density
        // here for an implicit panel is issue #525 bug #6: the panel's
        // declared and rendered sizes would then be computed against two
        // disagreeing formulas. An *explicit* `output` means real
        // multi-monitor placement, where the other display's own physical
        // density is exactly what's wanted.
        spec.dpr = if spec.output.is_some() {
            out.map(|o| o.dpr).unwrap_or(dpr)
        } else {
            dpr
        };
        // Resolve "unspecified" to the primary Screen's real name, so a panel
        // and a wallpaper that mean the same monitor agree on one key — that is
        // how `backdrop` pairs them up.
        spec.output = Some(name.clone());
        if spec.kind == tauler::SurfaceKind::Wallpaper {
            if let Some(out) = out {
                // A wallpaper is always exactly its display: geometry comes from
                // the output, never from the layout file. Tracking the origin here
                // too means a monitor that moves shows up as a spec change, which
                // is what triggers the repaint.
                spec.width = (out.width as f32 / spec.dpr).round() as u32;
                spec.height = (out.height as f32 / spec.dpr).round() as u32;
                spec.x = out.x as i32;
                spec.y = out.y as i32;
            }
        }
    }
    let mod_init = mod_init_fn();

    let module_bins: std::collections::HashSet<String> =
        out.module_calls.iter().map(|(b, _)| b.clone()).collect();
    let stream_specs = stream_calls_to_specs(&out.stream_calls)
        .into_iter()
        .filter(|s| match s {
            StreamSource::Process(p) => !module_bins.contains(&p.identity.bin),
            StreamSource::BuiltIn(_) => true,
        })
        .collect::<Vec<_>>();
    let module_specs: Vec<StreamSource> = out
        .module_calls
        .iter()
        .map(|(bin, jsx_props)| {
            StreamSource::Process(ProcessSpec {
                identity: ProcessIdentity {
                    bin: bin.clone(),
                    key: bin.clone(),
                },
                args: vec![],
                env: std::collections::BTreeMap::new(),
                current_dir: None,
                props: Some(merge_module_props(&mod_init, jsx_props)),
            })
        })
        .collect();
    let combined: Vec<StreamSource> = stream_specs.into_iter().chain(module_specs).collect();
    handle.set_desired(combined);

    let surface_errors = surface_set.reconcile_all(specs, &mut output_map.clone(), outputs, trace);
    log_lifecycle_errors(surface_errors);
    true
}

/// Merge a module's JSX-declared props (`useService(bin, { gaps: {..} })`) into
/// the derived init payload. Init keys win: that payload is the module
/// protocol, not user-editable state.
fn merge_module_props(
    mod_init: &serde_json::Value,
    jsx_props: &serde_json::Value,
) -> serde_json::Value {
    let (Some(init_map), Some(jsx_map)) = (mod_init.as_object(), jsx_props.as_object()) else {
        return mod_init.clone();
    };
    let mut merged = jsx_map.clone();
    for (k, v) in init_map {
        merged.insert(k.clone(), v.clone());
    }
    serde_json::Value::Object(merged)
}

/// The environment every module is told about at startup.
///
/// Facts only. tauler used to also derive `config: {left, right, outer_gap}` —
/// its guess at the i3 gaps the panels imply — and send it to *every* module,
/// including ones with no idea what it meant. That guess could never be right:
/// i3 reserves nothing for override-redirect windows, and has no left/right
/// dock concept at all (`W_DOCK_TOP`/`W_DOCK_BOTTOM` are its only variants), so
/// what to reserve is a decision, not a consequence of geometry. The layout
/// file now states it as a prop (`useService(bin, { gaps })`), which passes through
/// untouched.
fn make_mod_init_value(
    backend: &str,
    output_name: &str,
    dpi: f32,
    screen_width_logical: u32,
    screen_height_logical: u32,
) -> serde_json::Value {
    serde_json::json!({
        "type": "init",
        "backend": backend,
        "output": output_name,
        "dpi": dpi,
        "screen_width": screen_width_logical,
        "screen_height": screen_height_logical,
    })
}

// ---------------------------------------------------------------------------
// App — non-generic, DM lives on the presenter thread
// ---------------------------------------------------------------------------

pub(crate) struct TickReceivers {
    pub(crate) item_rx: mpsc::Receiver<((String, Option<String>), String)>,
    pub(crate) bin_reload_rx: mpsc::Receiver<()>,
    pub(crate) reload_rx: mpsc::Receiver<()>,
}

#[cfg(not(target_os = "macos"))]
pub(crate) struct X11Init {
    pub(crate) panel_ctx: PanelContext,
    pub(crate) jsx_ctx: serde_json::Value,
}

/// macOS reports a backing scale factor, not DPI, so `dpi = dpr * 96`.
#[cfg(target_os = "macos")]
pub(crate) const DEFAULT_DPI: f32 = 96.0;

#[cfg(target_os = "macos")]
pub(crate) struct MacInit {
    pub(crate) command_tx: CommandSender,
    pub(crate) event_rx: mpsc::Receiver<PresenterEvent>,
    pub(crate) screen_width_logical: u32,
    pub(crate) screen_height_logical: u32,
    pub(crate) dpr: f32,
    pub(crate) output_name: String,
}

/// The loop's side of the draw runtime (`tauler::d3_figure`): which D3Figures
/// to ask for, and the drawings coming back.
struct Figures {
    /// Respawned with the reconciler on every load; `None` until the first.
    runtime: Option<tauler::d3_figure::draw::DrawRuntime>,
    /// The current runtime's generation, increased on every spawn: drawings
    /// from an earlier runtime are ignored on arrival.
    generation: u64,
    /// Handed to each new runtime; kept so `drawn_rx` outlives every runtime.
    drawn_tx: mpsc::Sender<tauler::d3_figure::draw::Drawn>,
    drawn_rx: mpsc::Receiver<tauler::d3_figure::draw::Drawn>,
    /// Told about each new runtime ([`Requests::after_reload`]): it draws with
    /// the layout it loaded, so every key is asked for again, while each figure
    /// keeps showing what it showed until its new drawing arrives.
    ///
    /// [`Requests::after_reload`]: tauler::d3_figure::requests::Requests::after_reload
    requests: tauler::d3_figure::requests::Requests,
    /// What a runtime pings after sending a drawing, so the loop wakes for it.
    notifier: mpsc::SyncSender<()>,
}

impl Figures {
    fn new(notifier: mpsc::SyncSender<()>) -> Self {
        let (drawn_tx, drawn_rx) = mpsc::channel();
        Self {
            runtime: None,
            generation: 0,
            drawn_tx,
            drawn_rx,
            requests: Default::default(),
            notifier,
        }
    }

    /// Ask the runtime for every figure in `out` not asked for yet, drawn with
    /// `out`'s inputs, and show each changed figure's previous Picture until its
    /// own arrives.
    ///
    /// Plans nothing while there is no runtime: [`App::spawn_draw_runtime`]
    /// plans the latest eval itself, once [`Self::requests`] knows about the
    /// new runtime.
    fn request(&mut self, out: &tauler::jsx::EvalOutput) {
        let Some(runtime) = &self.runtime else { return };
        let plan = self.requests.plan(&out.figure_calls);
        for (key, from) in &plan.fallbacks {
            tauler::render::picture::set_fallback(key, from);
        }
        // Only with something to draw, so an unchanged Tick never wakes the
        // runtime; the named keys ride along and bound what it keeps pending.
        if !plan.draw.is_empty() {
            runtime.request(self.requests.named(), plan.draw, Arc::clone(&out.inputs));
        }
    }

    /// Store every drawing the current runtime sent as its key's Picture;
    /// whether any arrived. Drawings from a runtime dropped by a reload are
    /// ignored ([`tauler::d3_figure::draw::current_only`]).
    fn store_drawn(&mut self) -> bool {
        let mut any = false;
        let arrived =
            tauler::d3_figure::draw::current_only(self.generation, self.drawn_rx.try_iter());
        for drawn in arrived {
            self.requests.arrived(&drawn.key);
            tauler::render::picture::set_picture(&drawn.key, drawn.svg);
            any = true;
        }
        if any {
            // Each arrival supersedes the key its figure showed before; without
            // this the old SVG and its bitmap live until the next reload.
            // `retain` keeps the fallbacks the named keys still show.
            let named = self.requests.named();
            tauler::render::picture::retain_pictures(|k| named.contains(k));
        }
        any
    }
}

/// Whether a handler has changed state that no Tick has shown yet (issue #271, see
/// `src/state.rs`).
///
/// DECISION: a handler's state write sets a flag and pings the Notifier; the next Pass
/// reads the flag where it reads "did a stream value change" and ticks. Reason:
/// [`App::tick`] decides whether to tick before it drains the presenter's events, which
/// is where handlers run, so the write is always made after that Pass's decision; the
/// ping ends the wait that follows, and the Pass it starts sees the flag. The loop's
/// order does not move. Evidence: `a_handlers_state_write_ticks_once_in_the_pass_after_it`
/// below drives the real `DataLoop::run` with this type in `App::tick`'s order: five
/// handler calls drained by one Pass cause exactly one Tick, in the Pass after, and it
/// reads all five writes. Rejected: evaluating again at the end of the same Pass — it
/// saves one Coalescing floor (2 ms) and lets a Pass tick twice, once for streams and
/// once for state, with a present between them.
/// SPEC: handlers that run in one Pass cause one Tick however many of them write, and a
/// handler that changes nothing causes none.
struct StateWake {
    dirty: bool,
    notifier: mpsc::SyncSender<()>,
}

impl StateWake {
    fn new(notifier: mpsc::SyncSender<()>) -> Self {
        Self {
            dirty: false,
            notifier,
        }
    }

    /// A handler returned; `state_changed` is what it reported.
    fn handler_ran(&mut self, state_changed: bool) {
        if state_changed && !self.dirty {
            self.dirty = true;
            // Full means a ping is already waiting, which is all this asks for.
            let _ = self.notifier.try_send(());
        }
    }

    /// Whether to tick for state, asked once per Pass.
    fn take(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

/// How long a Tick's repaint waits for the drawings it asked for, so the
/// update and its Pictures land in one repaint instead of two (issue #686).
const HOLD_FOR_DRAWINGS: std::time::Duration = std::time::Duration::from_millis(100);

/// A Tick's eval whose repaint waits for its figures' drawings.
struct Held {
    out: tauler::jsx::EvalOutput,
    trace: Option<Trace>,
    since: std::time::Instant,
}

/// The render evaluator for one load of the layout, on the app's store: a Store the
/// load declares finds the value an earlier load left in `state`.
fn render_evaluator(
    source: &str,
    ctx: serde_json::Value,
    layout_path: &std::path::Path,
    pkg_ctx: Option<tauler::pkg::PackageContext>,
    state: &tauler::jsx::SharedState,
) -> Result<tauler::jsx::JsxEvaluator, tauler::jsx::JsError> {
    let state = Arc::clone(state);
    match pkg_ctx {
        Some(pkg_ctx) => tauler::jsx::JsxEvaluator::new_with_packages(
            source,
            ctx,
            Some(layout_path),
            pkg_ctx,
            state,
        ),
        None => tauler::jsx::JsxEvaluator::new_with_state(source, ctx, Some(layout_path), state),
    }
}

/// Forget every state the layout now in use did not declare. Called once a reload, or a
/// rebuild for a screen change, has succeeded; a failed one keeps the old evaluator and
/// never gets here, so it drops nothing.
///
/// DECISION (local Stores, `tauler-core/src/local_store.rs`): a local Store is
/// declared by a render, not by a module load, so "declared" is what the new
/// evaluator's modules declared and what its last render that returned declared
/// (`JsxEvaluator::state_identities`). Reason: with the modules alone every local
/// Store would be dropped by every reload. Tests:
/// `a_local_store_survives_a_layout_reload_and_is_dropped_with_its_component` and
/// `a_failed_reload_keeps_every_local_store` below.
///
/// RISK (accepted, owner: the maintainer): a reload empties every Stream, and the eval
/// that decides it runs with none
/// (`handle_layout_reload`), so a component that is only written once a Stream has a
/// value is not written by that eval, and its local Stores are dropped by the reload
/// (`a_reload_drops_a_local_store_whose_component_needs_a_stream_value` below). It is
/// the rule "a render that does not declare it drops it" applied to that eval, and the
/// first Tick after the reload would drop them anyway, for the same reason.
/// Kill: a layout edit that resets the open rows of a stream-fed list is felt in use —
/// then the Streams keep their last values across a reload, or the drop after a
/// reload keeps every `local://` identity until the first Tick with stream values.
/// Cost: small.
///
/// DECISION: "declared" is what the render evaluator declared, by the end of the eval
/// that decided the reload. Reason: the reconciler and draw runtimes load the same
/// layout file and their `store(...)` calls store nothing (`StateAccess` in
/// `src/jsx.rs`), so no state exists that only they could name; and they are built
/// later, on their own threads, so waiting for their sets would make the drop depend
/// on when a thread starts.
fn drop_undeclared_states(state: &tauler::jsx::SharedState, evaluator: &tauler::jsx::JsxEvaluator) {
    let declared = evaluator.state_identities();
    state.lock().unwrap().retain_identities(&declared);
}

pub(crate) struct App {
    theme: Theme,
    /// The directory a layout is resolved from — `~/.config/tauler` in practice. Kept
    /// unconditionally (unlike `layout_source`, which may be `None`) so a reload can
    /// retry detection if nothing was found at boot.
    config_dir: std::path::PathBuf,
    /// Which files the layout is made of, chosen once — `None` if neither format was
    /// found. Re-detected on a reload only while still `None`; once a format is found it
    /// is locked in for the process's lifetime (`docs/adr/0036`: switching formats needs
    /// a restart).
    layout_source: Option<tauler::layout_source::LayoutSource>,
    dpr: f32,
    dpi: f32,
    /// "x11", "wayland" or "macos"; reported to modules.
    backend: &'static str,
    output_name: String,
    screen_width_logical: u32,
    screen_height_logical: u32,
    output_map: HashMap<String, OutputInfo>,
    surfaces: SurfaceSets,
    import_watches: OptativeSet<WatchedPath>,
    theme_file_watch: OptativeSet<WatchedPath>,
    watcher: SharedWatcher,
    /// Paths `main.rs`'s watcher callback treats as reload-worthy beyond the
    /// fixed top-level layout files — kept in sync with `import_watches` and
    /// `theme_file_watch` by `WatchedPath`'s `Lifecycle` impl.
    interesting: InterestingPaths,
    /// Shared with the reconciler thread, which evaluates the same layout file
    /// against the same data on its own schedule (ADR 0034).
    stream_values: tauler::units::SharedStreamValues,
    jsx_evaluator: Option<tauler::jsx::JsxEvaluator>,
    /// The JS source `jsx_evaluator` was built from. A screen change rebuilds from this,
    /// not from the layout file, which may be half-edited by then.
    layout_js: String,
    /// Every Store of the layout (issue #271, `src/state.rs`). Owned here so it
    /// outlives each evaluator a reload replaces; the reconciler and draw runtimes
    /// are handed the same one, to read.
    state: tauler::jsx::SharedState,
    /// Dropped and respawned on every layout reload; `None` until the first
    /// layout loads.
    reconciler: Option<tauler::units::Reconciler>,
    handle: DataLoopHandle,
    jsx_ctx: serde_json::Value,
    item_rx: mpsc::Receiver<((String, Option<String>), String)>,
    bin_reload_rx: mpsc::Receiver<()>,
    reload_rx: mpsc::Receiver<()>,
    /// Shared across reloads (and both the render and reconciler evaluators) so
    /// its in-flight dedup table means something — see `docs/adr/0041`.
    fetch_manager: Arc<tauler::pkg::fetch_manager::FetchManager>,
    /// `~/.cache/tauler/pkg` in practice. Fixed for the process's lifetime, like
    /// `config_dir`.
    pkg_cache_root: std::path::PathBuf,
    /// Fetcher for the `"d3"` import; shared like `fetch_manager` so its
    /// in-flight flag dedupes downloads across reloads.
    d3_fetcher: Arc<tauler::d3_figure::fetch::Fetcher>,
    stop: Arc<AtomicBool>,
    last_tick: Arc<std::sync::atomic::AtomicU64>,
    outputs: SurfaceOutputs,
    event_rx: mpsc::Receiver<PresenterEvent>,
    module_event_txs: ModuleEventTxs,
    /// The drag in progress, if any: the box it was pressed in and what it last sent
    /// (`docs/adr/0020`). The handler itself lives in the JS capture slot.
    capture: Option<Capture>,
    /// Keeps one intent in flight per module, so a module slower than the
    /// pointer is never handed a queue it cannot drain.
    outbox: Outbox,
    presenter_thread: Option<thread::JoinHandle<()>>,
    /// Per-panel accessibility adapters, pushed to an AT on repaint (ADR 0038/0039).
    #[cfg(target_os = "linux")]
    a11y: tauler::a11y::A11y,
    /// Activations an AT raised on its own thread, reduced to `(panel_id, path)`
    /// and drained here on the tick thread so they reach `resolve`/`send` (ADR 0038).
    #[cfg(target_os = "linux")]
    a11y_rx: mpsc::Receiver<(String, Vec<usize>)>,
    figures: Figures,
    state_wake: StateWake,
    /// See [`HOLD_FOR_DRAWINGS`].
    held: Option<Held>,
    /// The latest eval, as it came out of the evaluator: what a drawing that
    /// arrives is reconciled against, without evaluating again.
    last_eval: Option<tauler::jsx::EvalOutput>,
}

/// The command channel into a presenter, and the ping each send wakes it with.
#[cfg(not(target_os = "macos"))]
fn pinging_command_channel() -> (CommandSender, mpsc::Receiver<SurfaceCommand>, Ping) {
    let (tx, rx) = mpsc::channel();
    let ping = Ping::new().expect("creating the presenter's ping");
    let wake = ping.clone();
    (CommandSender::new(tx, move || wake.ping()), rx, ping)
}

/// Start the render worker and return the two channels a reconciled surface
/// writes to.
///
/// The worker is not joined on shutdown and holds nothing but memory: it may be
/// part-way through a rasterization that no longer matters, and waiting for
/// those pixels would only delay the re-exec. Dropping [`SurfaceOutputs`] closes
/// its job channel, which is what tells it to stop.
fn spawn_render_worker(command_tx: CommandSender) -> SurfaceOutputs {
    let (jobs, job_rx) = mpsc::channel();
    let commands = command_tx.clone();
    thread::spawn(move || tauler::render::worker::run(job_rx, command_tx));
    SurfaceOutputs {
        commands,
        jobs,
        trace: None,
    }
}

/// The layout and config a [`tauler::layout_source::LayoutSource`] resolves to right now,
/// or `None` when nothing is configured or the layout/JS itself is unreadable — the
/// caller draws nothing rather than crash, same as a missing file always has.
///
/// An unusable *config* (invalid frontmatter, or invalid `config.yaml` on the legacy
/// path) is different: it ends the process, same reasoning `docs/adr/0052` gives for an
/// unusable `theme.file`, extended in `docs/adr/0036` to the whole config. This is a
/// startup-only policy — call it from a constructor or `initial_load`, never from a
/// reload handler, which must never exit.
pub(crate) fn load_layout_or_exit(
    source: Option<&tauler::layout_source::LayoutSource>,
) -> Option<tauler::layout_source::LoadedLayout> {
    let Some(source) = source else {
        tracing::error!("no layout file found (checked layout.op.mdx and layout.jsx)");
        return None;
    };
    match tauler::layout_source::load(source) {
        Ok(loaded) => Some(loaded),
        Err(
            e @ (tauler::layout_source::LayoutLoadError::Config { .. }
            | tauler::layout_source::LayoutLoadError::Frontmatter { .. }),
        ) => {
            tracing::error!(error = %e, "unusable layout config");
            eprintln!("tauler: {e}");
            std::process::exit(1);
        }
        Err(e) => {
            tracing::error!(error = %e, "layout load error");
            None
        }
    }
}

/// Why a `theme.file` the config named could not be turned into a [`Theme`].
#[derive(Debug)]
enum ThemeLoadError {
    Read {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    Parse {
        path: std::path::PathBuf,
        source: serde_yaml::Error,
    },
    /// The file parsed but leaves core or ANSI tokens undefined, or has a value that is not a colour
    /// (`Theme::validated`).
    Invalid(tauler::theme::InvalidTheme),
    /// `theme.name` matched no built-in.
    Unknown(tauler::theme::builtin::UnknownTheme),
    /// Both `theme.name` and `theme.file` were set.
    Ambiguous,
}

impl std::fmt::Display for ThemeLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(f, "cannot read theme file {}: {source}", path.display())
            }
            Self::Parse { path, source } => {
                write!(f, "invalid theme YAML in {}: {source}", path.display())
            }
            Self::Invalid(e) => write!(f, "{e}"),
            Self::Unknown(e) => write!(f, "{e}"),
            Self::Ambiguous => write!(f, "theme.name and theme.file are both set; use one"),
        }
    }
}

/// TERM: **Theme source** — where a bar's theme comes from: the shipped default (neither
/// field set), a built-in by `theme.name`, or a YAML file by `theme.file`.
/// Avoid: theme selection.
///
/// DECISION: two optional fields, not an enum, so that naming both is representable and fails
/// at load ([`ThemeLoadError::Ambiguous`]) under the same startup/reload policy as every other
/// unusable theme (`docs/adr/0052`). Rejected: an enum built by a fallible constructor — every
/// caller would then need a second error path for "the config was already bad".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ThemeSource {
    file: Option<std::path::PathBuf>,
    name: Option<String>,
    /// `theme.mode`: picks the shipped default's variant when no theme is named, and overrides the
    /// mode a named theme carries when one is. Only the label changes — the colours are the
    /// theme's — so it decides which `dark:` / `light:` class variants apply and nothing else.
    mode: Option<ThemeMode>,
}

impl ThemeSource {
    /// The theme this source names, or the shipped default when it names none.
    ///
    /// A source that is named but unusable is an error rather than a fall back to the
    /// default — the default palette is chroma 0 on every token, so substituting it renders a
    /// bar that looks deliberate in the wrong colours. What to do about that error is the
    /// caller's, and differs between startup and a reload (`docs/adr/0052`).
    ///
    /// SPEC: every theme loaded here defines every core and ANSI token
    /// (`Theme::complete`). A *user's* file that falls below the contrast floor only warns —
    /// built-ins are held to it by a test, a user's deliberately low-contrast rice is theirs.
    fn load(&self) -> Result<Theme, ThemeLoadError> {
        let theme = match (&self.file, &self.name) {
            (Some(_), Some(_)) => return Err(ThemeLoadError::Ambiguous),
            (None, Some(name)) => {
                tauler::theme::builtin::by_name(name).map_err(ThemeLoadError::Unknown)?
            }
            (None, None) => {
                return Ok(tauler::theme::builtin::default_for(
                    self.mode.unwrap_or(ThemeMode::Dark),
                ))
            }
            (Some(path), None) => {
                let source =
                    std::fs::read_to_string(path).map_err(|source| ThemeLoadError::Read {
                        path: path.clone(),
                        source,
                    })?;
                let theme = Theme::from_yaml(&source)
                    .map_err(|source| ThemeLoadError::Parse {
                        path: path.clone(),
                        source,
                    })?
                    .validated()
                    .map_err(ThemeLoadError::Invalid)?;
                for f in
                    tauler::theme::contrast::failures(&theme, tauler::theme::contrast::HARD_FLOOR)
                {
                    tracing::warn!(
                        theme = %theme.name,
                        pair = format!("{} on {}", f.foreground, f.surface),
                        ratio = ?f.ratio,
                        "low-contrast pair in theme file (below 3:1)"
                    );
                }
                theme
            }
        };
        Ok(with_mode_override(theme, self.mode))
    }
}

/// `theme` with `theme.mode` applied: only the mode label changes, never the colours.
fn with_mode_override(theme: Theme, wanted: Option<ThemeMode>) -> Theme {
    match wanted {
        Some(wanted) if wanted != theme.mode => {
            tracing::info!(
                theme = %theme.name,
                theme_mode = ?theme.mode,
                ?wanted,
                "theme.mode overrides the mode the theme carries"
            );
            Theme {
                mode: wanted,
                ..theme
            }
        }
        _ => theme,
    }
}

/// What a loaded config asks tauler to render with: where the theme comes from.
///
/// Loading it is [`ThemeSource::load`]'s job. The two are separate because naming no source
/// is not a failure while naming one tauler cannot use is, and only the caller knows which of
/// those it can survive.
fn theme_source_from(config: &TaulerConfig) -> ThemeSource {
    let file = config
        .theme
        .file
        .as_deref()
        .map(tauler::config::expand_tilde);
    ThemeSource {
        file,
        name: config.theme.name.clone(),
        mode: config.theme.mode,
    }
}

/// The theme to start with, or no tauler at all (`docs/adr/0052`).
///
/// Startup has no palette on screen to keep, so an unusable theme (a bad `theme.file`, an unknown
/// `theme.name`, both set, or one with missing or invalid colours) ends the process.
/// The reason goes to stderr as well as the log, because a bar that never appears is read at
/// the terminal it was launched from.
fn load_theme_or_exit(source: &ThemeSource) -> Theme {
    match source.load() {
        Ok(theme) => theme,
        Err(e) => {
            tracing::error!(error = %e, "unusable theme");
            eprintln!("tauler: {e}");
            std::process::exit(1);
        }
    }
}

/// Replace the fonts with `fonts`, then evaluate the reloaded layout against them: the
/// output a reload installs.
///
/// The trial eval that let the reload go ahead ran before the fonts were replaced, so
/// every `measureText` in it answered for the old fonts (`docs/adr/0046`). Installing that
/// would draw the first frame with stale widths, and a D3Figure keyed on them would ask the
/// Draw runtime, which measures with the new fonts, for a key it never produces. A layout
/// that passed the trial eval and throws now throws only because of a width; `trial` is
/// installed then, so the bar keeps the reloaded layout rather than nothing.
fn eval_with_reloaded_fonts(
    evaluator: &tauler::jsx::JsxEvaluator,
    fonts: tauler::config::FontConfig,
    trial: tauler::jsx::EvalOutput,
) -> tauler::jsx::EvalOutput {
    tauler::reload_font_config(fonts);
    evaluator.eval(&HashMap::new()).unwrap_or_else(|e| {
        tracing::error!(error = %e, "JSX eval error with the reloaded fonts, installing the trial eval");
        trial
    })
}

/// The theme to render with after a config reload: the newly loaded one, or the one already on
/// screen when the new one cannot be loaded (`docs/adr/0052`).
///
/// Unlike startup this never exits. A reload fires on every write to the file, so an editor
/// saving it half-written is an ordinary event, and ending a running bar over one would be a
/// worse failure than the stale palette it replaces.
///
/// SPEC: the theme that stays still takes the new `theme.mode`. The mode is a separate line of
/// the config; a reload that changed it and happened to break the theme must not quietly keep the
/// old label.
fn theme_after_reload(
    current: &Theme,
    loaded: Result<Theme, ThemeLoadError>,
    mode: Option<ThemeMode>,
) -> Theme {
    match loaded {
        Ok(theme) => theme,
        Err(e) => {
            tracing::error!(error = %e, "could not load the theme, keeping the theme already in use");
            with_mode_override(current.clone(), mode)
        }
    }
}

/// `base` (the layout's `ctx`) with the active theme under `theme` ([`Theme::ctx_json`]).
///
/// The evaluators take it at construction, so every change to it has to rebuild them: a theme
/// change arrives as a layout reload (`handle_layout_reload`), a screen change goes through
/// `rebuild_for_screen`.
fn jsx_ctx_with_theme(base: &serde_json::Value, theme: &Theme) -> serde_json::Value {
    let mut ctx = base.clone();
    ctx["theme"] = theme.ctx_json();
    ctx
}

impl App {
    #[cfg(not(target_os = "macos"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_x11(
        x11: X11Init,
        handle: DataLoopHandle,
        rx: TickReceivers,
        config_dir: std::path::PathBuf,
        layout_source: Option<tauler::layout_source::LayoutSource>,
        module_event_txs: ModuleEventTxs,
        stop: Arc<AtomicBool>,
        last_tick: Arc<std::sync::atomic::AtomicU64>,
        watcher: SharedWatcher,
        interesting: InterestingPaths,
        notifier: mpsc::SyncSender<()>,
        fetch_manager: Arc<tauler::pkg::fetch_manager::FetchManager>,
        pkg_cache_root: std::path::PathBuf,
        d3_fetcher: Arc<tauler::d3_figure::fetch::Fetcher>,
    ) -> Self {
        let X11Init { panel_ctx, jsx_ctx } = x11;
        let dpr = panel_ctx.dpr;
        let dpi = panel_ctx.dpi;
        let output_name = panel_ctx.output_name.clone();
        let screen_width_logical = panel_ctx.screen_width_logical;
        let screen_height_logical = panel_ctx.screen_height_logical;
        let output_map: HashMap<String, OutputInfo> = (*panel_ctx.output_map).clone();
        let (command_tx, command_rx, ping) = pinging_command_channel();
        let (event_tx, event_rx) = mpsc::channel();
        let events = PresenterEvents::new(event_tx, notifier.clone());
        let pt = PresentationThread::new(panel_ctx);
        let presenter_thread = thread::spawn(move || {
            run_x11_presenter_thread(pt, command_rx, ping, events);
        });
        let config = load_layout_or_exit(layout_source.as_ref())
            .map(|l| l.config)
            .unwrap_or_default();
        let theme_source = theme_source_from(&config);
        let theme = load_theme_or_exit(&theme_source);
        let figures = Figures::new(notifier.clone());
        #[cfg(target_os = "linux")]
        let (a11y, a11y_rx) = tauler::a11y::A11y::new(notifier);
        let mut state = Self {
            theme,
            config_dir,
            layout_source,
            dpr,
            dpi,
            backend: "x11",
            output_name,
            screen_width_logical,
            screen_height_logical,
            output_map,
            surfaces: SurfaceSets::new(),
            import_watches: OptativeSet::new(),
            theme_file_watch: OptativeSet::new(),
            watcher,
            interesting,
            stream_values: Default::default(),
            reconciler: None,
            jsx_evaluator: None,
            layout_js: String::new(),
            state: Default::default(),
            handle,
            jsx_ctx,
            item_rx: rx.item_rx,
            bin_reload_rx: rx.bin_reload_rx,
            reload_rx: rx.reload_rx,
            fetch_manager,
            pkg_cache_root,
            d3_fetcher,
            stop,
            last_tick,
            outputs: spawn_render_worker(command_tx),
            event_rx,
            module_event_txs,
            capture: None,
            outbox: Outbox::new(),
            presenter_thread: Some(presenter_thread),
            #[cfg(target_os = "linux")]
            a11y,
            #[cfg(target_os = "linux")]
            a11y_rx,
            state_wake: StateWake::new(figures.notifier.clone()),
            figures,
            held: None,
            last_eval: None,
        };
        state.initial_load();
        state.reconcile_theme_file_watch(theme_source.file);
        state
    }

    #[cfg(target_os = "linux")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_wayland(
        server: WaylandDisplayServer,
        handle: DataLoopHandle,
        rx: TickReceivers,
        config_dir: std::path::PathBuf,
        layout_source: Option<tauler::layout_source::LayoutSource>,
        module_event_txs: ModuleEventTxs,
        stop: Arc<AtomicBool>,
        last_tick: Arc<std::sync::atomic::AtomicU64>,
        watcher: SharedWatcher,
        interesting: InterestingPaths,
        notifier: mpsc::SyncSender<()>,
        fetch_manager: Arc<tauler::pkg::fetch_manager::FetchManager>,
        pkg_cache_root: std::path::PathBuf,
        d3_fetcher: Arc<tauler::d3_figure::fetch::Fetcher>,
    ) -> Self {
        let (screen_width, screen_height) = server.primary_output_size().unwrap_or((1920, 1080));
        let initial_dpr = server.primary_output_scale();
        let jsx_ctx = serde_json::json!({
            "output": "wayland",
            "dpi": 96.0,
            "screen_width": screen_width,
            "screen_height": screen_height,
        });
        let (command_tx, command_rx, ping) = pinging_command_channel();
        let (event_tx, event_rx) = mpsc::channel();
        let events = PresenterEvents::new(event_tx, notifier.clone());
        let pt = PresentationThread::new(server);
        let presenter_thread = thread::spawn(move || {
            run_wayland_presenter_thread(pt, command_rx, ping, events);
        });
        let config = load_layout_or_exit(layout_source.as_ref())
            .map(|l| l.config)
            .unwrap_or_default();
        let theme_source = theme_source_from(&config);
        let theme = load_theme_or_exit(&theme_source);
        let figures = Figures::new(notifier.clone());
        let (a11y, a11y_rx) = tauler::a11y::A11y::new(notifier);
        let mut state = Self {
            theme,
            config_dir,
            layout_source,
            dpr: initial_dpr,
            dpi: 96.0,
            backend: "wayland",
            output_name: String::new(),
            screen_width_logical: screen_width,
            screen_height_logical: screen_height,
            output_map: HashMap::new(),
            surfaces: SurfaceSets::new(),
            import_watches: OptativeSet::new(),
            theme_file_watch: OptativeSet::new(),
            watcher,
            interesting,
            stream_values: Default::default(),
            reconciler: None,
            jsx_evaluator: None,
            layout_js: String::new(),
            state: Default::default(),
            handle,
            jsx_ctx,
            item_rx: rx.item_rx,
            bin_reload_rx: rx.bin_reload_rx,
            reload_rx: rx.reload_rx,
            fetch_manager,
            pkg_cache_root,
            d3_fetcher,
            stop,
            last_tick,
            outputs: spawn_render_worker(command_tx),
            event_rx,
            module_event_txs,
            capture: None,
            outbox: Outbox::new(),
            presenter_thread: Some(presenter_thread),
            a11y,
            a11y_rx,
            state_wake: StateWake::new(figures.notifier.clone()),
            figures,
            held: None,
            last_eval: None,
        };
        state.initial_load();
        state.reconcile_theme_file_watch(theme_source.file);
        state
    }

    /// Spawns no presenter thread: on macOS the presenter is already on the
    /// main thread, so the channel ends are passed in.
    #[cfg(target_os = "macos")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_macos(
        mac: MacInit,
        handle: DataLoopHandle,
        rx: TickReceivers,
        config_dir: std::path::PathBuf,
        layout_source: Option<tauler::layout_source::LayoutSource>,
        module_event_txs: ModuleEventTxs,
        stop: Arc<AtomicBool>,
        last_tick: Arc<std::sync::atomic::AtomicU64>,
        watcher: SharedWatcher,
        interesting: InterestingPaths,
        notifier: mpsc::SyncSender<()>,
        fetch_manager: Arc<tauler::pkg::fetch_manager::FetchManager>,
        pkg_cache_root: std::path::PathBuf,
        d3_fetcher: Arc<tauler::d3_figure::fetch::Fetcher>,
    ) -> Self {
        let MacInit {
            command_tx,
            event_rx,
            screen_width_logical,
            screen_height_logical,
            dpr,
            output_name,
        } = mac;
        let jsx_ctx = serde_json::json!({
            "output": output_name,
            "dpi": dpr * DEFAULT_DPI,
            "screen_width": screen_width_logical,
            "screen_height": screen_height_logical,
        });
        // `apply_eval_result` silently drops panels whose output is missing here.
        let output_map = HashMap::from([(
            output_name.clone(),
            OutputInfo {
                name: output_name.clone(),
                x: 0,
                y: 0,
                // Physical pixels, as randr reports them: a `<wallpaper>` takes
                // its size from here and is rasterized at that size.
                width: (screen_width_logical as f32 * dpr).round() as u32,
                height: (screen_height_logical as f32 * dpr).round() as u32,
                dpr,
            },
        )]);
        let config = load_layout_or_exit(layout_source.as_ref())
            .map(|l| l.config)
            .unwrap_or_default();
        let theme_source = theme_source_from(&config);
        let theme = load_theme_or_exit(&theme_source);
        let mut state = Self {
            theme,
            config_dir,
            layout_source,
            dpr,
            dpi: dpr * DEFAULT_DPI,
            backend: "macos",
            output_name,
            screen_width_logical,
            screen_height_logical,
            output_map,
            surfaces: SurfaceSets::new(),
            import_watches: OptativeSet::new(),
            theme_file_watch: OptativeSet::new(),
            watcher,
            interesting,
            stream_values: Default::default(),
            reconciler: None,
            jsx_evaluator: None,
            layout_js: String::new(),
            state: Default::default(),
            handle,
            jsx_ctx,
            item_rx: rx.item_rx,
            bin_reload_rx: rx.bin_reload_rx,
            reload_rx: rx.reload_rx,
            fetch_manager,
            pkg_cache_root,
            d3_fetcher,
            stop,
            last_tick,
            outputs: spawn_render_worker(command_tx),
            event_rx,
            module_event_txs,
            capture: None,
            outbox: Outbox::new(),
            presenter_thread: None,
            state_wake: StateWake::new(notifier.clone()),
            figures: Figures::new(notifier),
            held: None,
            last_eval: None,
        };
        state.initial_load();
        state.reconcile_theme_file_watch(theme_source.file);
        state
    }

    /// `trace` is the Trace of the input this eval answers, if any; it reaches
    /// every repaint the reconcile requests (ADR 0042).
    fn apply_eval_result_dispatch(
        &mut self,
        out: &tauler::jsx::EvalOutput,
        trace: Option<Trace>,
    ) -> bool {
        // Newer than any held Tick: releasing that would paint the old output
        // over this one.
        self.held = None;
        self.last_eval = Some(out.clone());
        self.figures.request(out);
        self.reconcile_eval(out, trace)
    }

    /// A Tick's eval: like [`Self::apply_eval_result_dispatch`], but while a
    /// figure it names is being drawn the repaint waits (at most
    /// [`HOLD_FOR_DRAWINGS`]), so the update and the Picture arrive together.
    /// [`Self::release_held`] ends the wait.
    fn apply_tick_eval(
        &mut self,
        out: &tauler::jsx::EvalOutput,
        trace: Option<Trace>,
        interactive: bool,
    ) {
        self.last_eval = Some(out.clone());
        self.figures.request(out);
        // A reply to a person's input is never held (ADR 0042).
        if interactive || !self.figures.requests.drawing() {
            self.held = None;
            self.reconcile_eval(out, trace);
            return;
        }
        let since = match self.held.take() {
            Some(h) => h.since,
            None => {
                // Before the timer starts, so its wake cannot precede expiry.
                let since = std::time::Instant::now();
                let notifier = self.figures.notifier.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(HOLD_FOR_DRAWINGS);
                    let _ = notifier.try_send(());
                });
                since
            }
        };
        self.held = Some(Held {
            out: out.clone(),
            trace,
            since,
        });
    }

    /// Repaint the held eval once its drawings are in or the wait is over.
    /// Whether it did.
    ///
    /// `force` releases it now: input must resolve its handlers against the
    /// tree on screen, and handler ids belong to the newest eval's tree.
    fn release_held(&mut self, force: bool) -> bool {
        let Some(held) = &self.held else { return false };
        let expired = force || held.since.elapsed() >= HOLD_FOR_DRAWINGS;
        if self.figures.requests.drawing() && !expired {
            return false;
        }
        self.figures.requests.give_up();
        let Held { out, trace, .. } = self.held.take().expect("checked above");
        self.reconcile_eval(&out, trace);
        true
    }

    /// The reconcile half of [`Self::apply_eval_result_dispatch`]: also what a
    /// drawing arriving re-runs on [`Self::last_eval`], so a surface whose
    /// Picture changed repaints without a new eval.
    fn reconcile_eval(&mut self, out: &tauler::jsx::EvalOutput, trace: Option<Trace>) -> bool {
        let mut layout = out.layout.clone();
        resolve_theme_tokens(&mut layout, &self.theme);
        // An `<img src="…">` naming a file has to be read off disk and put in
        // the render context's image store before the frame is built; takumi
        // resolves `src` against that store and has no filesystem of its own.
        // Without this an `<img>` renders as nothing at all. A missing file and
        // an undecodable one still do, and the loader logs which it was.
        //
        // Per tick, but not per read: the loader skips any src already in the
        // store, so this is one read per distinct path for the process's life.
        tauler::preload_layout_images(&layout);
        let resolved_out = tauler::jsx::EvalOutput {
            layout,
            stream_calls: out.stream_calls.clone(),
            module_calls: out.module_calls.clone(),
            figure_calls: out.figure_calls.clone(),
            inputs: out.inputs.clone(),
        };
        let (dpr, dpi, sw, sh) = (
            self.dpr,
            self.dpi,
            self.screen_width_logical,
            self.screen_height_logical,
        );
        let backend = self.backend;
        let output_name = self.output_name.clone();
        apply_eval_result(
            &resolved_out,
            dpr,
            &self.output_name,
            &self.output_map,
            &self.handle,
            &mut self.surfaces,
            &mut self.outputs,
            &move || make_mod_init_value(backend, &output_name, dpi, sw, sh),
            trace,
        )
    }

    fn reconcile_watch_set(
        set: &mut OptativeSet<WatchedPath>,
        desired: impl IntoIterator<Item = WatchedPath>,
        ctx: &mut WatchCtx,
    ) {
        log_lifecycle_errors(set.reconcile(desired, ctx, &mut ()));
    }

    fn watch_ctx(&self) -> WatchCtx {
        WatchCtx {
            watcher: self.watcher.clone(),
            interesting: self.interesting.clone(),
        }
    }

    fn reconcile_import_watches(&mut self, paths: Vec<std::path::PathBuf>) {
        let mut ctx = self.watch_ctx();
        Self::reconcile_watch_set(
            &mut self.import_watches,
            paths.into_iter().map(WatchedPath),
            &mut ctx,
        );
    }

    fn reconcile_theme_file_watch(&mut self, path: Option<std::path::PathBuf>) {
        let mut ctx = self.watch_ctx();
        Self::reconcile_watch_set(
            &mut self.theme_file_watch,
            theme_file_watch_desired(path),
            &mut ctx,
        );
    }

    /// Where a sibling Lockfile lives for whichever `LayoutSource` was actually
    /// resolved, plus the shared `FetchManager`/cache root — everything
    /// `GitPackageResolver` needs, per `docs/adr/0041`. `None` only if no layout
    /// source has ever been found, which every call site here has already ruled
    /// out by the time it asks.
    fn package_context(&self) -> Option<tauler::pkg::PackageContext> {
        let lockfile_path = self.layout_source.as_ref()?.dir().join("tauler-pkg.lock");
        Some(tauler::pkg::PackageContext {
            fetch_manager: Arc::clone(&self.fetch_manager),
            lockfile_path,
            cache_root: self.pkg_cache_root.clone(),
            d3: Arc::clone(&self.d3_fetcher),
        })
    }

    /// Tell the render worker how much `config` lets the frame cache hold. Sent
    /// before the layout it came with is drawn.
    fn send_frame_cache_limit(&self, config: &TaulerConfig) {
        let _ = self
            .outputs
            .jobs
            .send(tauler::render::worker::RenderJob::FrameCacheLimit {
                bytes: config.memory.frame_cache_bytes(),
            });
    }

    fn initial_load(&mut self) {
        let Some(loaded) = load_layout_or_exit(self.layout_source.as_ref()) else {
            return;
        };
        self.send_frame_cache_limit(&loaded.config);
        // `load_layout_or_exit` returned `Some`, so there is a source.
        let layout_path = self.layout_source.as_ref().unwrap().path().to_path_buf();
        let source = loaded.js_source;
        let t = std::time::Instant::now();
        let ctx = jsx_ctx_with_theme(&self.jsx_ctx, &self.theme);
        let evaluator = render_evaluator(
            &source,
            ctx,
            &layout_path,
            self.package_context(),
            &self.state,
        );
        let evaluator = match evaluator {
            Ok(e) => e,
            Err(e) => {
                tracing::error!(error = %e, "JSX compile error");
                return;
            }
        };
        let eval_out = evaluator.eval(&self.stream_values.read().unwrap());
        match eval_out {
            Ok(out) => {
                tracing::debug!(elapsed_ms = t.elapsed().as_millis(), "jsx eval");
                self.install_evaluator(evaluator, &out, source, &layout_path);
            }
            Err(e) => tracing::error!(error = %e, "JSX eval error"),
        }
    }

    /// Hand the layout file to a fresh reconciler thread, stopping the one it
    /// replaces first.
    ///
    /// This happens whether or not the layout declares a Unit, because only the
    /// reconciler runtime can answer that and a layout can start declaring one
    /// between two Ticks. The cost of being wrong is one module evaluation per
    /// load, which ADR 0034 already accounts for; the cost of guessing wrong the
    /// other way would be a Unit that silently never reconciles.
    fn spawn_reconciler(&mut self, source: &str, layout_path: &std::path::Path, theme: &Theme) {
        if self.jsx_evaluator.is_none() {
            return;
        }
        self.reconciler = None;
        self.reconciler = Some(tauler::units::Reconciler::spawn(
            source.to_string(),
            jsx_ctx_with_theme(&self.jsx_ctx, theme),
            Some(layout_path.to_path_buf()),
            std::sync::Arc::clone(&self.stream_values),
            self.package_context(),
            Arc::clone(&self.state),
        ));
    }

    /// Hand the layout file to a fresh draw runtime (`tauler::d3_figure::draw`),
    /// stopping the one it replaces first, and ask it for the latest eval's
    /// figures.
    ///
    /// Spawned on every load, like the reconciler, with or without a Package
    /// context and whether or not the layout has a D3Figure: the runtime builds
    /// its evaluator on its first request and loads d3 on its first draw, so an
    /// idle one costs a parked thread.
    ///
    /// `ctx` is not part of an eval's [`tauler::jsx::EvalInputs`]: the render,
    /// reconciler and Draw runtimes are all built from the same `ctx` together,
    /// by [`Self::install_evaluator`].
    fn spawn_draw_runtime(&mut self, source: &str, layout_path: &std::path::Path, theme: &Theme) {
        self.figures.runtime = None;
        self.figures.generation += 1;
        self.figures.runtime = Some(tauler::d3_figure::draw::DrawRuntime::spawn(
            source.to_string(),
            jsx_ctx_with_theme(&self.jsx_ctx, theme),
            Some(layout_path.to_path_buf()),
            self.package_context(),
            self.figures.drawn_tx.clone(),
            self.figures.notifier.clone(),
            self.figures.generation,
            Arc::clone(&self.state),
        ));
        self.figures.requests.after_reload();
        if let Some(out) = &self.last_eval {
            self.figures.request(out);
        }
    }

    /// Put `evaluator` and `out`, its eval, in use in place of whatever was: the
    /// surfaces, the import watches, the reconciler and draw runtimes, the Stores.
    fn install_evaluator(
        &mut self,
        evaluator: tauler::jsx::JsxEvaluator,
        out: &tauler::jsx::EvalOutput,
        source: String,
        layout_path: &std::path::Path,
    ) {
        let loaded_paths = evaluator.loaded_paths();
        // The old layout's runtime must not be asked for the new layout's
        // figures; the new one is, once spawned below.
        self.figures.runtime = None;
        self.apply_eval_result_dispatch(out, None);
        self.jsx_evaluator = Some(evaluator);
        self.reconcile_import_watches(loaded_paths);
        self.spawn_reconciler(&source, layout_path, &self.theme.clone());
        // Every figure keeps its Picture until the new runtime's drawing
        // replaces it; `store_drawn` drops the old layout's Pictures then.
        self.spawn_draw_runtime(&source, layout_path, &self.theme.clone());
        self.layout_js = source;
        // After the old layout's reconciler and draw runtimes are gone, so neither
        // reads a Store that has just vanished.
        if let Some(evaluator) = self.jsx_evaluator.as_ref() {
            drop_undeclared_states(&self.state, evaluator);
        }
    }

    /// Rebuild the layout in use on the `ctx` a screen change left in `jsx_ctx`. Unlike a
    /// reload, Streams, fonts and theme stay. `false` if there is no layout, or it fails
    /// on the new `ctx`: the evaluator in use then stays, with the `ctx` it has.
    fn rebuild_for_screen(&mut self) -> bool {
        let (Some(_), Some(layout)) = (&self.jsx_evaluator, &self.layout_source) else {
            return false;
        };
        let layout_path = layout.path().to_path_buf();
        let rebuilt = render_evaluator(
            &self.layout_js,
            jsx_ctx_with_theme(&self.jsx_ctx, &self.theme),
            &layout_path,
            self.package_context(),
            &self.state,
        )
        .and_then(|evaluator| {
            let out = evaluator.eval(&self.stream_values.read().unwrap())?;
            Ok((evaluator, out))
        });
        match rebuilt {
            Ok((evaluator, out)) => {
                let source = std::mem::take(&mut self.layout_js);
                self.install_evaluator(evaluator, &out, source, &layout_path);
                true
            }
            Err(e) => {
                tracing::error!(
                    error = %e,
                    "the layout fails on the new screen, keeping the one in use with its old ctx"
                );
                false
            }
        }
    }

    fn handle_layout_reload(&mut self) -> bool {
        if self.reload_rx.try_recv().is_err() {
            return false;
        }

        // A format found at boot is locked in for the process's lifetime — switching
        // formats needs a restart (`docs/adr/0036`). Only retry detection here while
        // nothing was found yet, so a config created after a from-empty boot is still
        // picked up without one.
        if self.layout_source.is_none() {
            self.layout_source = tauler::layout_source::LayoutSource::detect(&self.config_dir);
        }
        let Some(source) = self.layout_source.clone() else {
            tracing::error!("no layout file found (checked layout.op.mdx and layout.jsx)");
            return false;
        };
        let loaded = match tauler::layout_source::load(&source) {
            Ok(loaded) => loaded,
            Err(e) => {
                tracing::error!(
                    error = %e,
                    "layout/config load error, keeping the layout already in use"
                );
                return false;
            }
        };

        // Construct and evaluate the new layout FIRST, entirely against local state — a
        // bad edit (a JS/JSX syntax error, or now, a `.schema.yaml` a layout imports
        // failing to parse) must leave the currently-running layout's evaluator,
        // reconciler, and dispatched Items untouched, the same "keep what's already in
        // use on a bad reload" choice `theme_after_reload` below already makes for the
        // theme file. Tearing `self.jsx_evaluator`/`self.reconciler` down unconditionally
        // before attempting this — the previous shape — meant any failure here blanked
        // the whole bar's reconciliation, not just the one thing that changed, until the
        // next successful reload (found by review, tracing this exact function).
        let layout_path = source.path().to_path_buf();
        let theme_source = theme_source_from(&loaded.config);
        // The theme the layout is evaluated against is the one it will be drawn with.
        let theme = theme_after_reload(&self.theme, theme_source.load(), theme_source.mode);
        let ctx = jsx_ctx_with_theme(&self.jsx_ctx, &theme);
        // Built on the store `initial_load` used, so it finds every state the old
        // evaluator left. The old one is still alive while this one loads (a failed
        // reload keeps it), so for that moment two evaluators hold the store; only the
        // new one's load declares, and nothing ticks in between.
        let evaluator = render_evaluator(
            &loaded.js_source,
            ctx,
            &layout_path,
            self.package_context(),
            &self.state,
        );
        let evaluator = match evaluator {
            Ok(evaluator) => evaluator,
            Err(e) => {
                tracing::error!(error = %e, "JSX compile error, keeping the layout already in use");
                return false;
            }
        };
        // Matches the emptied `stream_values` a successful reload commits below — the
        // new layout is evaluated exactly as it will be once installed, not against
        // stream data a reload is about to clear anyway. This eval only decides whether
        // the reload goes ahead: it measured text with the old fonts, so what is
        // installed is evaluated again once the new fonts are in.
        let trial = match evaluator.eval(&HashMap::new()) {
            Ok(out) => out,
            Err(e) => {
                tracing::error!(error = %e, "JSX eval error, keeping the layout already in use");
                return false;
            }
        };

        // Everything above succeeded — only now is it safe to replace state.
        let out = eval_with_reloaded_fonts(&evaluator, loaded.config.fonts.clone(), trial);
        // Every frame the worker has kept was drawn with the fonts just replaced.
        let _ = self
            .outputs
            .jobs
            .send(tauler::render::worker::RenderJob::FontsChanged);
        self.send_frame_cache_limit(&loaded.config);
        self.theme = theme;

        self.handle.set_desired(vec![]);
        self.stream_values.write().unwrap().clear();
        self.install_evaluator(evaluator, &out, loaded.js_source, &layout_path);
        self.reconcile_theme_file_watch(theme_source.file);
        tracing::info!("layout reloaded");
        true
    }

    /// One pointer event, run through the capture state machine (`docs/adr/0020`).
    ///
    /// A press hit-tests, fires `on_click` and `on_drag`, and starts a capture if the
    /// element has one. A motion never hit-tests: it measures against the box the press
    /// snapshotted, which is what lets a drag outlive the ticks it spans. A release ends
    /// the capture and dispatches nothing.
    fn on_pointer(&mut self, event: PointerEvent) {
        match event.phase {
            PointerPhase::Release => self.end_capture(),
            PointerPhase::Move => self.pointer_moved(&event),
            PointerPhase::Press => {
                self.end_capture();
                self.pointer_pressed(&event);
            }
        }
    }

    fn end_capture(&mut self) {
        if self.capture.take().is_some() {
            if let Some(evaluator) = self.jsx_evaluator.as_ref() {
                evaluator.release_handler();
            }
        }
    }

    /// Resolve a handler to the intents it wants sent, calling into JavaScript if it is
    /// a function rather than an array (`docs/adr/0021`).
    fn resolve(
        &mut self,
        value: &serde_json::Value,
        pointer: &serde_json::Value,
    ) -> Option<serde_json::Value> {
        match read_handler(value)? {
            Handler::Intents(intents) => Some(intents),
            Handler::Function(id) => {
                let outcome = self
                    .jsx_evaluator
                    .as_ref()?
                    .invoke_handler_outcome(id, pointer);
                // A state-only write moves no stream, so nothing else would tick for
                // it (issue #271; the order of events is on [`StateWake`]).
                self.state_wake.handler_ran(outcome.state_changed);
                outcome.intents
            }
        }
    }

    /// Hand a handler's intents to their modules, one channel at a time.
    ///
    /// `supersedable` is what a drag produces: intents describing where the
    /// pointer is, of which only the newest is worth sending. A click is not
    /// that — it describes something that happened — so it goes out whatever
    /// else is in flight.
    ///
    /// `trace` is the Trace of the pointer event these intents answer, if any;
    /// each intent carries a copy into the outbox (ADR 0042).
    fn send(&mut self, intents: &serde_json::Value, supersedable: bool, mut trace: Option<Trace>) {
        let Some(list) = intents.as_array() else {
            tracing::warn!(intents = %intents, "intents is not an array");
            return;
        };
        if let Some(t) = trace.as_mut() {
            t.mark_now("pass");
        }
        let now = std::time::Instant::now();
        for intent in list {
            let (Some(channel), Some(event)) = (
                intent.get("channel").and_then(|c| c.as_str()),
                intent.get("event"),
            ) else {
                tracing::warn!(intent = %intent, "intent has no channel or no event");
                continue;
            };
            if supersedable {
                if let Some((ready, _)) =
                    self.outbox
                        .offer(now, channel, event.clone(), trace.clone())
                {
                    self.write(channel, ready);
                }
            } else {
                self.outbox.urgent(now, channel, trace.clone());
                self.write(channel, event.clone());
            }
        }
    }

    /// Put one event on one module's stdin.
    fn write(&self, channel: &str, event: serde_json::Value) {
        let txs = self.module_event_txs.lock().unwrap();
        match txs.get(channel) {
            Some(tx) => {
                let ok = tx.send(event).is_ok();
                tracing::debug!(channel, ok, "intent dispatched");
            }
            None => tracing::warn!(
                channel,
                known = ?txs.keys().collect::<Vec<_>>(),
                "intent channel not found"
            ),
        }
    }

    fn pointer_pressed(&mut self, event: &PointerEvent) {
        let Some(spec) = self.surfaces.spec(&event.panel_id) else {
            return;
        };
        if spec.content.is_null() {
            return;
        }
        let content = spec.content.clone();
        let Some(hit) = hit_test(
            &content,
            event.phys_width,
            event.phys_height,
            event.dpr,
            event.x,
            event.y,
        ) else {
            tracing::debug!(x = event.x, y = event.y, "pointer: nothing under the press");
            return;
        };
        // On a press the pointer is the press, so the two points coincide.
        let press = (event.x, event.y);
        let pointer = hit.rect.pointer(press, press, event.dpr, event.buttons);

        if let Some(intents) = hit
            .on_click
            .as_ref()
            .and_then(|h| self.resolve(h, &pointer))
        {
            self.send(&intents, false, event.trace.clone());
        }

        // A press is the first drag event, so a plain click still sets a value and a
        // control needs only the one handler (`docs/adr/0020`).
        let Some(on_drag) = hit.on_drag.as_ref() else {
            return;
        };
        if let (Some(Handler::Function(id)), Some(evaluator)) =
            (read_handler(on_drag), self.jsx_evaluator.as_ref())
        {
            evaluator.capture_handler(id);
        }
        let mut capture = Capture::new(event.panel_id.clone(), hit.rect, event.dpr, press);
        if let Some(intents) = self.resolve(on_drag, &pointer) {
            self.send(&intents, false, event.trace.clone());
            capture.seed(intents);
        }
        self.capture = Some(capture);
    }

    /// A motion during a capture. No hit test: the box was snapshotted at press, which is
    /// both what makes this cheap and what lets it survive a tick.
    fn pointer_moved(&mut self, event: &PointerEvent) {
        let Some(capture) = self.capture.as_ref() else {
            return;
        };
        if capture.panel_id != event.panel_id {
            return;
        }
        let pointer = capture.pointer((event.x, event.y), event.buttons);
        let Some(outcome) = self
            .jsx_evaluator
            .as_ref()
            .map(|e| e.invoke_captured_handler_outcome(&pointer))
        else {
            return;
        };
        self.state_wake.handler_ran(outcome.state_changed);
        let Some(intents) = outcome.intents else {
            return;
        };
        if self.capture.as_mut().is_some_and(|c| c.is_new(&intents)) {
            self.send(&intents, true, event.trace.clone());
        }
    }

    /// Push every panel's a11y tree to the AT, if one is attached.
    ///
    /// Reconciles the per-panel adapters to the current panel set; each rebuild is
    /// gated by `update_if_active`, so with no AT attached nothing is built (ADR
    /// 0039).
    #[cfg(target_os = "linux")]
    fn update_a11y(&mut self) {
        let panels: Vec<tauler::a11y::PanelInfo> = self
            .surfaces
            .panel_specs()
            .into_iter()
            .filter(|s| s.kind == tauler::SurfaceKind::Panel)
            .map(|s| tauler::a11y::PanelInfo {
                id: s.id.clone(),
                content: s.content.clone(),
                width: (s.width as f32 * s.dpr).round() as u32,
                height: (s.height as f32 * s.dpr).round() as u32,
                dpr: s.dpr,
            })
            .collect();
        self.a11y.reconcile(&panels);
    }

    /// Handle activations an AT raised: each is a `(panel_id, path)` reduced on the
    /// platform thread, re-derived and dispatched here so a `$handler` reaches the
    /// QuickJS runtime (ADR 0038).
    #[cfg(target_os = "linux")]
    fn drain_a11y_actions(&mut self) {
        let actions: Vec<(String, Vec<usize>)> = self.a11y_rx.try_iter().collect();
        if !actions.is_empty() {
            self.release_held(true);
        }
        for (panel_id, path) in actions {
            self.activate(panel_id, path);
        }
    }

    /// Fire a node's `on_click` as an AT activation: a press at the box origin
    /// (`x`/`y`/`press_x`/`press_y` of `0`, real width and height — ADR 0038).
    #[cfg(target_os = "linux")]
    fn activate(&mut self, panel_id: String, path: Vec<usize>) {
        let Some(spec) = self.surfaces.spec(&panel_id) else {
            return;
        };
        if spec.kind != tauler::SurfaceKind::Panel || spec.content.is_null() {
            return;
        }
        let width = (spec.width as f32 * spec.dpr).round() as u32;
        let height = (spec.height as f32 * spec.dpr).round() as u32;
        let content = spec.content.clone();
        let dpr = spec.dpr;
        let Some((on_click, rect)) =
            tauler::a11y::click_at_path(&content, width, height, dpr, &path)
        else {
            return;
        };
        // The ADR fabricates the pointer as a press at the element's box origin,
        // so `x`/`y`/`press_x`/`press_y` are `0` (ADR 0038). `Rect::pointer`
        // measures from the box's top-left, so the "where the pointer is" and
        // "where it went down" points are the box's own origin — not the panel's.
        let pointer = rect.pointer(
            (rect.x, rect.y),
            (rect.x, rect.y),
            dpr,
            tauler::a11y::ACTIVATE_BUTTONS,
        );
        if let Some(intents) = self.resolve(&on_click, &pointer) {
            self.send(&intents, false, None);
        }
    }

    pub(crate) fn tick(&mut self) {
        self.last_tick.store(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            Ordering::Relaxed,
        );

        // A handler that changed state in an earlier Pass asked for this Tick.
        let mut changed = self.state_wake.take();

        let mut answered: Vec<String> = Vec::new();
        let mut interactive = false;
        while let Ok((key, value)) = self.item_rx.try_recv() {
            answered.push(key.0.clone());
            let stale = self.stream_values.read().unwrap().get(&key) != Some(&value);
            if stale {
                self.stream_values.write().unwrap().insert(key, value);
                changed = true;
            }
        }

        // A module that emitted a line has read what it was last sent, so its
        // channel is free for whatever the drag has produced since. The line is
        // attributed to the intent that was in flight, and that intent's Trace
        // becomes this Pass's: the first one answered, if several were.
        let now = std::time::Instant::now();
        let mut tick_trace: Option<Trace> = None;
        for channel in answered {
            let Answered {
                replied,
                trace,
                next,
            } = self.outbox.answered(now, &channel);
            interactive |= replied;
            if let (None, Some(mut t)) = (tick_trace.as_ref(), trace) {
                t.mark_now("answered");
                tick_trace = Some(t);
            }
            if let Some((next, _)) = next {
                self.write(&channel, next);
            }
        }
        // And a module that never answers must not be silenced for good.
        for (channel, intent, _) in self.outbox.released(now) {
            self.write(&channel, intent);
        }

        if changed {
            // What an eval costs is a question for `benches/pipeline.rs`, which
            // can ask it repeatably. It used to be logged from here, at INFO, on
            // every pass — which is to say several dozen times a second.
            let eval_out = self
                .jsx_evaluator
                .as_ref()
                .map(|e| e.eval(&self.stream_values.read().unwrap()));
            if let Some(t) = tick_trace.as_mut() {
                t.mark_now("eval");
            }
            if let Some(eval_result) = eval_out {
                match eval_result {
                    Ok(out) => {
                        self.apply_tick_eval(&out, tick_trace, interactive);
                    }
                    Err(e) => tracing::error!(error = %e, "JSX re-eval error"),
                }
            }
        }

        if self.bin_reload_rx.try_recv().is_ok() {
            tracing::info!("binary changed, restarting...");
            self.stop.store(true, Ordering::Relaxed);
            return;
        }

        self.handle_layout_reload();

        // Collect before acting: a pass drains everything that arrived since the
        // last one, and a run of motions in that batch is worth exactly one
        // handler call. Acting event-by-event as they were drained is what made
        // a fast drag cost a QuickJS invocation per motion event.
        let events: Vec<PresenterEvent> = self.event_rx.try_iter().collect();
        if !events.is_empty() {
            self.release_held(true);
        }
        for event in tauler::pointer::compress_motion(events) {
            match event {
                PresenterEvent::NeedsRender => {} // no-op: reconciler handles rendering
                PresenterEvent::OutputsChanged {
                    outputs,
                    primary_name,
                    context_dpr,
                    context_dpi,
                } => {
                    self.output_map = outputs
                        .iter()
                        .map(|o| (o.name.clone(), o.clone()))
                        .collect();
                    // Re-resolved fresh by the presenter thread on every event
                    // (issue #525 bug #3) rather than trusted from construction
                    // or picked via an unordered Vec — see `resolve_primary_output_name`.
                    self.output_name = primary_name;
                    // `context_dpr` (not a specific Screen's own RandR-mm `dpr`)
                    // is what `ctx.screen_width` and an implicit-primary panel
                    // are computed against. Rederiving it from the primary
                    // Screen's RandR density here was issue #525 bug #6's other
                    // half: it silently reintroduced the two-formula divergence
                    // on every hotplug/rotation, even with the panel-level split
                    // above fixed.
                    self.dpr = context_dpr;
                    self.dpi = context_dpi;
                    let old_ctx = self.jsx_ctx.clone();
                    if let Some(primary) = self.output_map.get(&self.output_name) {
                        let screen_width = (primary.width as f32 / self.dpr).round() as u32;
                        let screen_height = (primary.height as f32 / self.dpr).round() as u32;
                        self.jsx_ctx["screen_width"] = serde_json::json!(screen_width);
                        self.jsx_ctx["screen_height"] = serde_json::json!(screen_height);
                        self.jsx_ctx["dpi"] = serde_json::json!(self.dpi);
                        // On Wayland `ctx.output` is documented to be "wayland".
                        if self.backend != "wayland" {
                            self.jsx_ctx["output"] = serde_json::json!(self.output_name);
                        }
                        self.screen_width_logical = screen_width;
                        self.screen_height_logical = screen_height;
                        tracing::info!(
                            screen_width,
                            screen_height,
                            dpr = self.dpr,
                            "outputs changed"
                        );
                        const DPR_DIVERGENCE_THRESHOLD: f32 = 0.1;
                        if tauler::x11::outputs::dprs_diverge(
                            self.dpr,
                            primary.dpr,
                            DPR_DIVERGENCE_THRESHOLD,
                        ) {
                            tracing::warn!(
                                context_dpr = self.dpr,
                                output_dpr = primary.dpr,
                                output = %self.output_name,
                                "Xft.dpi-derived DPR and the primary output's own RandR-mm density disagree by more than 10% — panels may render at an unexpected size (issue #525 bug #6)"
                            );
                        }
                    }
                    // One change can send several events, and Wayland sends one at startup:
                    // only a `ctx` that differs is worth a rebuild.
                    let rebuilt = self.jsx_ctx != old_ctx && self.rebuild_for_screen();
                    // Otherwise the panels still need placing on the new `output_map`.
                    let eval_out = self
                        .jsx_evaluator
                        .as_ref()
                        .filter(|_| !rebuilt)
                        .map(|e| e.eval(&self.stream_values.read().unwrap()));
                    // `apply_eval_result_dispatch` re-reconciles with the just-updated
                    // `self.output_map` as reconcile context, so an anchored panel
                    // whose resolved geometry changed here — even with an unchanged
                    // declared spec — gets a `Move` from `reconcile_self` itself
                    // (issue #537). No separate repositioning pass needed.
                    if let Some(eval_result) = eval_out {
                        match eval_result {
                            Ok(out) => {
                                self.apply_eval_result_dispatch(&out, None);
                            }
                            Err(e) => {
                                tracing::error!(error = %e, "JSX re-eval error on output change")
                            }
                        }
                    }
                }
                PresenterEvent::Pointer(event) => self.on_pointer(event),
                PresenterEvent::SurfaceLost { id } => {
                    // The window is gone, so the store's record of it is a lie
                    // that would keep the panel gone for the life of the process
                    // (issue #452). Forget it and reconcile the latest output so
                    // `enter` runs again now rather than at the next eval.
                    self.surfaces.forget(&id);
                    if let Some(out) = self.last_eval.take() {
                        self.reconcile_eval(&out, None);
                        self.last_eval = Some(out);
                    }
                }
            }
        }

        // A drawing changes no eval output, only the Picture its key names, so
        // reconcile the latest output again: surfaces whose Picture stamp moved
        // repaint, the rest stay as they are.
        let arrived = self.figures.store_drawn();
        if self.release_held(false) {
            // The held eval's repaint carries the arrivals too.
        } else if arrived && self.held.is_none() {
            if let Some(out) = self.last_eval.take() {
                self.reconcile_eval(&out, None);
                self.last_eval = Some(out);
            }
        }

        #[cfg(target_os = "linux")]
        {
            self.update_a11y();
            self.drain_a11y_actions();
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        log_lifecycle_errors(self.surfaces.clear(&mut self.outputs));
        let _ = self.outputs.commands.send(SurfaceCommand::Shutdown);
        if let Some(h) = self.presenter_thread.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StateWake;
    use super::{
        apply_eval_result, eval_with_reloaded_fonts, load_layout_or_exit, make_mod_init_value,
        merge_module_props, stream_calls_to_specs, theme_after_reload, theme_file_watch_desired,
        theme_source_from, ThemeSource,
    };
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::mpsc;

    /// Tests that set the process-global fonts hold this, so one cannot swap them under another.
    static GLOBAL_FONTS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    use tauler::config::TaulerConfig;
    use tauler::data::data_loop::{DataLoop, StreamSource};
    use tauler::layout::OutputInfo;
    use tauler::presentation::{PresenterEvent, SurfaceCommand};
    use tauler::render::worker::RenderJob;
    use tauler::surface::{SurfaceOutputs, SurfaceSets};
    use tauler::theme::Theme;
    use tauler::theme::ThemeMode;

    /// Outputs wired to a stand-in for the worker, which answers a `Now` job with
    /// a blank frame of the right size and hands the id of every surface it is asked
    /// to repaint to the test.
    ///
    /// Nothing answers a `ReadWallpaper`, so a panel naming `tauler:root-bg` over a
    /// `<wallpaper>` would wait forever once the commands were drained.
    fn test_outputs() -> (
        SurfaceOutputs,
        mpsc::Receiver<SurfaceCommand>,
        mpsc::Receiver<String>,
    ) {
        let (commands, command_rx) = mpsc::channel::<SurfaceCommand>();
        let (jobs, job_rx) = mpsc::channel::<RenderJob>();
        let (repaints, repaint_rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                match job {
                    RenderJob::Now { request, reply } => {
                        let _ = reply.send(tauler::presentation::SurfaceFrame {
                            pixels: std::sync::Arc::new(vec![
                                0u8;
                                (request.width * request.height * 4)
                                    as usize
                            ]),
                            width: request.width,
                            height: request.height,
                            trace: None,
                        });
                    }
                    RenderJob::Repaint(request) => {
                        let _ = repaints.send(request.id);
                    }
                    _ => {}
                }
            }
        });
        (
            SurfaceOutputs {
                commands: commands.into(),
                jobs,
                trace: None,
            },
            command_rx,
            repaint_rx,
        )
    }

    /// A handler's state write reaches the screen in the Pass after the one that ran
    /// it, and handlers drained by one Pass cause one Tick between them (issue #271).
    ///
    /// This is not `App::tick` itself (`TestApp` below drives that): it is the real
    /// loop (`DataLoop::run`), a real evaluator and the real [`StateWake`], with the two
    /// steps of `App::tick` that matter restated in its order — decide whether to tick,
    /// then drain the presenter's events and run their handlers.
    #[test]
    fn a_handlers_state_write_ticks_once_in_the_pass_after_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        const CLICKS: usize = 5;
        #[derive(Debug)]
        enum Seen {
            /// The Pass that ran the handlers, and when the last one returned.
            Handlers { pass: u32, at: Instant },
            /// A Tick: its Pass, when, and the count the render read.
            Tick { pass: u32, at: Instant, count: i64 },
        }

        let (mut data_loop, _handle) = DataLoop::new();
        let notifier = data_loop.notifier();
        // What the presenter does for a press: queue the event, then ping.
        let (click_tx, click_rx) = mpsc::channel::<()>();
        let (seen_tx, seen_rx) = mpsc::channel::<Seen>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_for_run = Arc::clone(&stop);
        let wake_notifier = notifier.clone();

        let run = std::thread::spawn(move || {
            let evaluator = tauler::jsx::JsxEvaluator::new(
                r#"
import { store } from 'tauler'; const desk = store({ count: 0 });
export default () => <div on_click={() => { desk.count += 1; }} data-count={desk.count} />;
"#,
                serde_json::Value::Null,
                None,
            )
            .expect("layout compiles");
            let streams = HashMap::new();
            let mut last = evaluator.eval(&streams).expect("first eval");
            let mut wake = StateWake::new(wake_notifier);
            let mut pass = 0u32;
            data_loop.run(
                stop_for_run,
                |_item| {},
                || {
                    pass += 1;
                    // `App::tick`: the tick decision comes first...
                    if wake.take() {
                        last = evaluator.eval(&streams).expect("eval");
                        let _ = seen_tx.send(Seen::Tick {
                            pass,
                            at: Instant::now(),
                            count: last.layout["data-count"].as_i64().expect("a count"),
                        });
                    }
                    // ...and the presenter's events, with their handlers, after it.
                    let clicks = click_rx.try_iter().count();
                    for _ in 0..clicks {
                        let id = last.layout["on_click"]["$handler"]
                            .as_i64()
                            .expect("a handler");
                        let outcome =
                            evaluator.invoke_handler_outcome(id, &serde_json::Value::Null);
                        wake.handler_ran(outcome.state_changed);
                    }
                    if clicks > 0 {
                        let _ = seen_tx.send(Seen::Handlers {
                            pass,
                            at: Instant::now(),
                        });
                    }
                },
            );
        });

        // Let the loop finish its first Pass and block, as an idle bar does.
        std::thread::sleep(Duration::from_millis(100));
        for _ in 0..CLICKS {
            click_tx.send(()).unwrap();
        }
        let _ = notifier.try_send(());

        let wait = Duration::from_secs(5);
        let Seen::Handlers {
            pass: handler_pass,
            at: handled,
        } = seen_rx.recv_timeout(wait).expect("the handlers ran")
        else {
            panic!("a Tick came before any handler ran");
        };
        let Seen::Tick {
            pass: tick_pass,
            at: ticked,
            count,
        } = seen_rx.recv_timeout(wait).expect("a Tick followed")
        else {
            panic!("handlers ran twice");
        };
        // Nothing else may tick: wait out a supervision interval's worth of Passes.
        let extra = seen_rx.recv_timeout(Duration::from_millis(900));
        stop.store(true, Ordering::Relaxed);
        let _ = notifier.try_send(());
        let _ = run.join();

        assert_eq!(tick_pass, handler_pass + 1, "the Tick is the next Pass's");
        assert_eq!(count, CLICKS as i64, "one Tick reads every handler's write");
        assert!(extra.is_err(), "a second Tick or handler run: {extra:?}");
        let latency = ticked.duration_since(handled);
        println!("state write -> Tick: {latency:?}");
        assert!(
            latency < Duration::from_millis(100),
            "the Tick waited for the supervision timer, not the ping: {latency:?}"
        );
    }

    // ---- `App`'s store across reloads (issue #271, P4) ----
    //
    // These are not `App::handle_layout_reload` itself: they are its steps that touch
    // state, in its order, through the two functions it calls — `render_evaluator` on the
    // app's store, an eval that decides whether the reload goes ahead, and
    // `drop_undeclared_states` only when it did.

    /// What `App` keeps of a layout: the evaluator in use and the store that outlives it.
    struct Loaded {
        dir: tempfile::TempDir,
        state: tauler::jsx::SharedState,
        evaluator: tauler::jsx::JsxEvaluator,
    }

    impl Loaded {
        /// `App::initial_load`.
        fn initial(source: &str) -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let state = tauler::jsx::SharedState::default();
            let evaluator = super::render_evaluator(
                source,
                serde_json::Value::Null,
                &dir.path().join("layout.jsx"),
                None,
                &state,
            )
            .expect("the first layout loads");
            evaluator.eval(&HashMap::new()).expect("first eval");
            Self {
                dir,
                state,
                evaluator,
            }
        }

        /// `App::handle_layout_reload`: whether the new layout was installed.
        fn reload(&mut self, source: &str) -> bool {
            let Ok(evaluator) = super::render_evaluator(
                source,
                serde_json::Value::Null,
                &self.dir.path().join("layout.jsx"),
                None,
                &self.state,
            ) else {
                return false;
            };
            if evaluator.eval(&HashMap::new()).is_err() {
                return false;
            }
            self.evaluator = evaluator;
            super::drop_undeclared_states(&self.state, &self.evaluator);
            true
        }

        fn layout(&self) -> serde_json::Value {
            self.evaluator.eval(&HashMap::new()).expect("eval").layout
        }

        fn click(&self) {
            let id = self.layout()["on_click"]["$handler"]
                .as_i64()
                .expect("a handler");
            let outcome = self
                .evaluator
                .invoke_handler_outcome(id, &serde_json::Value::Null);
            assert!(outcome.state_changed, "precondition: the handler wrote");
        }

        fn has_state(&self, identity: &str) -> bool {
            self.state.lock().unwrap().snapshot(identity).is_some()
        }
    }

    const COUNTER: &str = r#"
import { store } from 'tauler'; const desk = store({ count: 0 });
const scratch = store({ note: "" });
export default () => <div on_click={() => { desk.count += 1; }} data-count={desk.count} />;
"#;

    #[test]
    fn a_store_written_by_a_handler_survives_a_layout_reload() {
        let mut app = Loaded::initial(COUNTER);
        app.click();
        assert_eq!(app.layout()["data-count"], 1);

        let edited = COUNTER.replace("data-count", "data-clicks");
        assert!(app.reload(&edited), "the edited layout loads");

        assert_eq!(
            app.layout()["data-clicks"],
            1,
            "the reloaded layout renders what the handler wrote before the reload"
        );
    }

    #[test]
    fn a_failed_reload_keeps_the_evaluator_and_every_state() {
        let mut app = Loaded::initial(COUNTER);
        app.click();

        // Neither declares `scratch`: one does not compile, one throws in its render.
        for broken in [
            "import { store } from 'tauler'; const desk = store({ count: 0 });\nexport default () => <div",
            "import { store } from 'tauler'; const desk = store({ count: 0 });\nexport default () => { throw new Error('no'); };",
        ] {
            assert!(!app.reload(broken), "must not load: {broken}");
            assert_eq!(
                app.layout()["data-count"],
                1,
                "the layout already in use still renders the written value"
            );
            assert!(app.has_state("layout.jsx#desk"));
            assert!(
                app.has_state("layout.jsx#scratch"),
                "a failed reload drops nothing"
            );
        }
    }

    #[test]
    fn a_reload_drops_the_states_the_new_layout_did_not_declare() {
        let mut app = Loaded::initial(COUNTER);
        app.click();
        assert!(app.has_state("layout.jsx#scratch"), "precondition");

        let without_scratch = COUNTER.replace("const scratch = store({ note: \"\" });", "");
        assert!(app.reload(&without_scratch));

        assert!(!app.has_state("layout.jsx#scratch"));
        assert_eq!(app.layout()["data-count"], 1, "a declared state is kept");

        // Declared again later, it starts from its default: nothing was kept.
        assert!(app.reload(COUNTER));
        assert_eq!(
            app.state
                .lock()
                .unwrap()
                .get("layout.jsx#scratch", "note")
                .map(|(value, _)| value.clone()),
            Some(serde_json::json!(""))
        );
    }

    // ---- Local Stores across reloads (`tauler-core/src/local_store.rs`, P5) ----

    const LOCAL_COUNTER: &str = r#"
import { store } from 'tauler';
function Counter() {
    const s = store({ count: 0 });
    return <div on_click={() => { s.count += 1; }} data-count={s.count} />;
}
export default () => <Counter />;
"#;

    const LOCAL_COUNTER_IDENTITY: &str = "local://layout.jsx#Counter > layout.jsx#Counter.s";

    #[test]
    fn a_local_store_survives_a_layout_reload_and_is_dropped_with_its_component() {
        let mut app = Loaded::initial(LOCAL_COUNTER);
        app.click();
        assert_eq!(app.layout()["data-count"], 1);

        let edited = LOCAL_COUNTER.replace("data-count", "data-clicks");
        assert!(app.reload(&edited), "the edited layout loads");
        assert_eq!(app.layout()["data-clicks"], 1);
        assert!(app.has_state(LOCAL_COUNTER_IDENTITY));

        // The component is renamed: its Store is a new one, and the old one is dropped.
        let renamed = LOCAL_COUNTER.replace("Counter", "Clicks");
        assert!(app.reload(&renamed));
        assert_eq!(app.layout()["data-count"], 0);
        assert!(!app.has_state(LOCAL_COUNTER_IDENTITY));
        assert!(app.has_state(&LOCAL_COUNTER_IDENTITY.replace("Counter", "Clicks")));
    }

    #[test]
    fn a_failed_reload_keeps_every_local_store() {
        let mut app = Loaded::initial(LOCAL_COUNTER);
        app.click();

        // One does not compile, one throws in its render before it declares anything.
        for broken in [
            "export default () => <div",
            "export default () => { throw new Error('no'); };",
        ] {
            assert!(!app.reload(broken), "must not load: {broken}");
        }
        assert!(app.has_state(LOCAL_COUNTER_IDENTITY));
        assert_eq!(app.layout()["data-count"], 1);
    }

    /// The RISK beside `drop_undeclared_states`: the eval that decides a reload has no
    /// stream values, so it does not write a component that needs one.
    #[test]
    fn a_reload_drops_a_local_store_whose_component_needs_a_stream_value() {
        let source = LOCAL_COUNTER.replace(
            "export default () => <Counter />;",
            "export default () => useStringStream('rows') === '' ? <div /> : <Counter />;",
        );
        let mut app = Loaded::initial(&source);
        let rows = HashMap::from([(("rows".to_string(), None), "a".to_string())]);
        app.evaluator.eval(&rows).expect("eval");
        assert!(app.has_state(LOCAL_COUNTER_IDENTITY), "precondition");

        assert!(app.reload(&source));
        assert!(!app.has_state(LOCAL_COUNTER_IDENTITY));
    }

    /// A State identity is the module and the name of the `const`, so a renamed Store
    /// is a new one: it starts from its default, the old name is dropped, and the
    /// Store beside it is not touched.
    #[test]
    fn renaming_a_stores_const_resets_that_store_and_no_other() {
        let mut app = Loaded::initial(COUNTER);
        app.click();
        app.state
            .lock()
            .unwrap()
            .set("layout.jsx#scratch", "note", serde_json::json!("kept"));

        let renamed = COUNTER.replace("desk", "table");
        assert!(app.reload(&renamed), "the renamed layout loads");

        assert_eq!(app.layout()["data-count"], 0, "`table` starts over");
        assert!(!app.has_state("layout.jsx#desk"), "the old name is dropped");
        assert_eq!(
            app.state
                .lock()
                .unwrap()
                .get("layout.jsx#scratch", "note")
                .map(|(value, _)| value.clone()),
            Some(serde_json::json!("kept"))
        );
    }

    fn make_eval_output(layout: serde_json::Value) -> tauler::jsx::EvalOutput {
        tauler::jsx::EvalOutput {
            layout,
            stream_calls: vec![],
            module_calls: vec![],
            figure_calls: vec![],
            inputs: Default::default(),
        }
    }

    fn noop_mod_init() -> serde_json::Value {
        serde_json::Value::Null
    }

    /// Claim A: apply_eval_result silently excludes any panel spec whose resolved output
    /// name is absent from the output_map. No SurfaceCommand::Create is sent for that spec.
    #[test]
    fn apply_eval_result_excludes_panel_with_unknown_output_name() {
        let layout = serde_json::json!({
            "type": "root",
            "children": [{
                "type": "panel",
                "id": "test-panel",
                "width": 100,
                "height": 200,
                "output": "HDMI-1",
                "anchor": "left"
            }]
        });
        let out = make_eval_output(layout);

        // output_map does NOT contain "HDMI-1"
        let output_map: HashMap<String, OutputInfo> = HashMap::new();

        let (_data_loop, handle) = DataLoop::new();
        let mut surface_set = SurfaceSets::new();
        let (mut outputs, command_rx, _repaints) = test_outputs();

        apply_eval_result(
            &out,
            1.0,
            "DP-4",
            &output_map,
            &handle,
            &mut surface_set,
            &mut outputs,
            &noop_mod_init,
            None,
        );

        let cmds: Vec<SurfaceCommand> = command_rx.try_iter().collect();
        let create_count = cmds
            .iter()
            .filter(|cmd| matches!(cmd, SurfaceCommand::Create { .. }))
            .count();
        assert_eq!(
            create_count, 0,
            "expected no SurfaceCommand::Create for a panel whose output \"HDMI-1\" is absent from output_map, but got {} Create commands",
            create_count
        );
    }

    /// Claim B: A panel spec with output: None uses ctx.output_name (the primary output name)
    /// as its resolved output. If that name is also absent from the output_map, the spec is
    /// excluded and no SurfaceCommand::Create is sent.
    #[test]
    fn apply_eval_result_excludes_panel_with_null_output_when_primary_output_absent() {
        let layout = serde_json::json!({
            "type": "root",
            "children": [{
                "type": "panel",
                "id": "test-panel-null-output",
                "width": 100,
                "height": 200,
                "output": null,
                "anchor": "left"
            }]
        });
        let out = make_eval_output(layout);

        // output_map is empty — the primary output name "DP-1" is also absent
        let output_map: HashMap<String, OutputInfo> = HashMap::new();

        let (_data_loop, handle) = DataLoop::new();
        let mut surface_set = SurfaceSets::new();
        let (mut outputs, command_rx, _repaints) = test_outputs();

        // primary output "DP-1" is not in output_map, so the null-output spec must be excluded
        apply_eval_result(
            &out,
            1.0,
            "DP-1",
            &output_map,
            &handle,
            &mut surface_set,
            &mut outputs,
            &noop_mod_init,
            None,
        );

        let cmds: Vec<SurfaceCommand> = command_rx.try_iter().collect();
        let create_count = cmds
            .iter()
            .filter(|cmd| matches!(cmd, SurfaceCommand::Create { .. }))
            .count();
        assert_eq!(
            create_count, 0,
            "expected no SurfaceCommand::Create when panel output is None and primary output is absent from output_map, but got {} Create commands",
            create_count
        );
    }

    fn output(name: &str, x: i16, y: i16, width: u32, height: u32, dpr: f32) -> OutputInfo {
        OutputInfo {
            name: name.to_string(),
            x,
            y,
            width,
            height,
            dpr,
        }
    }

    /// A reload's trial eval measures with the fonts the reload is about to replace.
    /// What it installs must be measured with the new ones, or the first frame after a
    /// font change draws stale widths (`docs/adr/0046`).
    #[test]
    fn a_reload_installs_the_layout_as_the_new_fonts_measure_it() {
        use tauler::config::FontConfig;
        let _fonts = GLOBAL_FONTS.lock().unwrap_or_else(|e| e.into_inner());
        tauler::init_global_ctx(FontConfig::default());
        let inter = FontConfig {
            primary_path: Some(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/fonts/inter/InterVariable.ttf"
                )
                .into(),
            ),
            files_only: true,
            ..Default::default()
        };
        tauler::reload_font_config(inter);
        let evaluator = tauler::jsx::JsxEvaluator::new(
            r#"export default function render() {
                return <div>{String(measureText("Hello", { family: "sans-serif", size: 11 }).width)}</div>;
            }"#,
            serde_json::Value::Null,
            None,
        )
        .unwrap();
        let trial = evaluator.eval(&HashMap::new()).unwrap();
        let no_fonts = FontConfig {
            files_only: true,
            ..Default::default()
        };

        let installed = eval_with_reloaded_fonts(&evaluator, no_fonts, trial.clone());

        let with_new_fonts = evaluator.eval(&HashMap::new()).unwrap();
        tauler::reload_font_config(FontConfig::default());
        assert_ne!(
            trial.layout, with_new_fonts.layout,
            "the two font sets measure differently"
        );
        assert_eq!(installed.layout, with_new_fonts.layout);
    }

    /// A surface that names no output means "the primary one". That has to be
    /// resolved to the primary's real name before reconciling, or a panel and a
    /// wallpaper meaning the same monitor carry different keys (`None` vs
    /// `Some("DP-1")`) and `backdrop` never pairs them up.
    #[test]
    fn apply_eval_result_resolves_an_unspecified_output_to_the_primary_name() {
        let _fonts = GLOBAL_FONTS.lock().unwrap_or_else(|e| e.into_inner());
        tauler::init_global_ctx(tauler::config::FontConfig::default());
        let layout = serde_json::json!({
            "type": "root",
            "children": [{ "type": "panel", "id": "p", "width": 10, "height": 10 }]
        });
        let out = make_eval_output(layout);
        let output_map: HashMap<String, OutputInfo> =
            [("DP-1".to_string(), output("DP-1", 0, 0, 2560, 1440, 1.0))]
                .into_iter()
                .collect();

        let (_data_loop, handle) = DataLoop::new();
        let mut surface_set = SurfaceSets::new();
        let (mut outputs, _command_rx, _repaints) = test_outputs();

        apply_eval_result(
            &out,
            1.0,
            "DP-1",
            &output_map,
            &handle,
            &mut surface_set,
            &mut outputs,
            &noop_mod_init,
            None,
        );

        assert_eq!(
            surface_set.spec("p").and_then(|s| s.output.as_deref()),
            Some("DP-1"),
            "a panel with no declared output must be reconciled under the primary output's name"
        );
    }

    /// Issue #525 bug #6: an implicit-output panel's declared size comes from
    /// JS layout math run against `ctx.screen_width` — computed against the
    /// context dpr (`apply_eval_result`'s `dpr` argument), not the primary
    /// output's own RandR-mm density. Using the latter for an implicit panel
    /// makes its declared and rendered sizes disagree.
    #[test]
    fn apply_eval_result_implicit_output_panel_uses_context_dpr_not_output_dpr() {
        let _fonts = GLOBAL_FONTS.lock().unwrap_or_else(|e| e.into_inner());
        tauler::init_global_ctx(tauler::config::FontConfig::default());
        let layout = serde_json::json!({
            "type": "root",
            "children": [{ "type": "panel", "id": "p", "width": 10, "height": 10 }]
        });
        let out = make_eval_output(layout);
        // The primary output's own RandR-mm density (2.0) deliberately
        // disagrees with the context dpr passed to apply_eval_result (1.0).
        let output_map: HashMap<String, OutputInfo> =
            [("DP-1".to_string(), output("DP-1", 0, 0, 2560, 1440, 2.0))]
                .into_iter()
                .collect();

        let (_data_loop, handle) = DataLoop::new();
        let mut surface_set = SurfaceSets::new();
        let (mut outputs, _command_rx, _repaints) = test_outputs();

        apply_eval_result(
            &out,
            1.0,
            "DP-1",
            &output_map,
            &handle,
            &mut surface_set,
            &mut outputs,
            &noop_mod_init,
            None,
        );

        assert_eq!(
            surface_set.spec("p").map(|s| s.dpr),
            Some(1.0),
            "an implicit-output panel must use the context dpr (1.0), not the primary output's own RandR density (2.0)"
        );
    }

    /// A `<wallpaper>` declares no geometry — it always covers its display
    /// exactly, so the dimensions come from the output, not the layout file.
    #[test]
    fn apply_eval_result_sizes_wallpaper_to_its_output() {
        let _fonts = GLOBAL_FONTS.lock().unwrap_or_else(|e| e.into_inner());
        tauler::init_global_ctx(tauler::config::FontConfig::default());
        let layout = serde_json::json!({
            "type": "root",
            "children": [{ "type": "wallpaper", "id": "bg", "output": "DP-1" }]
        });
        let out = make_eval_output(layout);
        let output_map: HashMap<String, OutputInfo> =
            [("DP-1".to_string(), output("DP-1", 100, 50, 2560, 1440, 2.0))]
                .into_iter()
                .collect();

        let (_data_loop, handle) = DataLoop::new();
        let mut surface_set = SurfaceSets::new();
        let (mut outputs, command_rx, _repaints) = test_outputs();

        apply_eval_result(
            &out,
            1.0,
            "DP-1",
            &output_map,
            &handle,
            &mut surface_set,
            &mut outputs,
            &noop_mod_init,
            None,
        );

        let cmds: Vec<SurfaceCommand> = command_rx.try_iter().collect();
        let Some(SurfaceCommand::PaintWallpaper { spec, frame }) = cmds
            .into_iter()
            .find(|c| matches!(c, SurfaceCommand::PaintWallpaper { .. }))
        else {
            panic!("expected a PaintWallpaper command for the wallpaper");
        };
        assert_eq!(
            (frame.width, frame.height),
            (2560, 1440),
            "the rendered buffer must be exactly the output's physical size"
        );
        assert_eq!(
            (spec.width, spec.height),
            (1280, 720),
            "logical dimensions must be the output size divided by its DPR"
        );
        assert_eq!(
            (spec.x, spec.y),
            (100, 50),
            "wallpaper position must track the output's origin"
        );
        assert_eq!(spec.dpr, 2.0);
    }

    fn wayland_mod_init() -> serde_json::Value {
        make_mod_init_value("wayland", "DP-1", 96.0, 0, 0)
    }

    /// A named output must not hide that the backend is Wayland: tauler-i3
    /// relies on `backend` to leave gaps alone.
    #[test]
    fn mod_init_wayland_with_named_output_reports_backend() {
        let result = wayland_mod_init();
        assert_eq!(result["output"].as_str(), Some("DP-1"));
        assert_eq!(result["backend"].as_str(), Some("wayland"));
    }

    #[test]
    fn mod_init_type_is_init() {
        let result = wayland_mod_init();
        assert_eq!(result["type"].as_str(), Some("init"));
    }

    #[test]
    /// `gaps` is an ordinary prop now: tauler neither derives nor rescales it,
    /// so whatever the layout declared is what the module receives. i3 applies
    /// `logical_px` itself, so a logical value must arrive intact.
    fn module_props_carry_jsx_declared_values_alongside_init() {
        let init = serde_json::json!({"type": "init", "output": "DP-4"});
        let jsx = serde_json::json!({"gaps": {"left": 272, "top": 26}});
        let merged = merge_module_props(&init, &jsx);
        assert_eq!(merged["gaps"]["left"].as_u64(), Some(272));
        assert_eq!(merged["gaps"]["top"].as_u64(), Some(26));
        assert_eq!(merged["output"].as_str(), Some("DP-4"));
    }

    /// The init payload is a protocol, not user-editable state — a JSX prop
    /// must not be able to redefine `type` and break module parsing.
    #[test]
    fn init_keys_win_over_conflicting_jsx_props() {
        let init = serde_json::json!({"type": "init", "config": {"left": 250}});
        let jsx = serde_json::json!({"type": "bogus", "config": {"left": 1}});
        let merged = merge_module_props(&init, &jsx);
        assert_eq!(merged["type"].as_str(), Some("init"));
        assert_eq!(merged["config"]["left"].as_u64(), Some(250));
    }

    #[test]
    fn merge_is_a_noop_when_the_module_declares_no_props() {
        let init = serde_json::json!({"type": "init", "config": {"left": 250}});
        assert_eq!(merge_module_props(&init, &serde_json::Value::Null), init);
    }

    #[test]
    fn stream_calls_to_specs_maps_calls_to_process_specs() {
        use tauler::data::data_loop::Resource;

        let calls = vec![
            ("bash".to_string(), None),
            ("python".to_string(), Some("print('hi')".to_string())),
        ];
        let specs = stream_calls_to_specs(&calls);
        assert_eq!(specs.len(), 2);
        let StreamSource::Process(ref s0) = specs[0] else {
            panic!("expected Process")
        };
        assert_eq!(s0.identity.bin, "bash");
        assert!(s0.args.is_empty(), "no-script call should have no args");
        let StreamSource::Process(ref s1) = specs[1] else {
            panic!("expected Process")
        };
        assert_eq!(s1.identity.bin, "python");
        assert_eq!(
            s1.args,
            vec![Resource::File {
                content: "print('hi')".to_string()
            }]
        );
    }

    #[test]
    fn stream_calls_to_specs_routes_tauler_prefix_to_builtin() {
        let calls = vec![(tauler::scheme::OUTPUTS.to_string(), None)];
        let specs = stream_calls_to_specs(&calls);
        assert_eq!(specs.len(), 1);
        assert!(
            matches!(specs[0], StreamSource::BuiltIn(_)),
            "tauler: prefix must map to BuiltIn"
        );
    }

    /// Claim: when theme.file is set to a tilde path in config, theme_source_from returns
    /// the tilde-expanded absolute path.
    #[test]
    fn theme_source_from_expands_the_path_when_file_is_configured() {
        let config = TaulerConfig::from_yaml("theme:\n  file: ~/some/theme.yaml\n")
            .expect("valid yaml should parse");

        let source = theme_source_from(&config);

        let home = std::env::var("HOME").expect("HOME must be set");
        let expected = PathBuf::from(&home).join("some/theme.yaml");
        assert_eq!(
            source.file,
            Some(expected),
            "tilde in theme.file must be expanded to the real HOME directory"
        );
    }

    /// Claim: when no theme.file is configured, theme_source_from returns None so the
    /// caller knows there is no file to watch.
    #[test]
    fn theme_source_from_has_no_file_when_none_is_configured() {
        let config =
            TaulerConfig::from_yaml("theme:\n  mode: dark\n").expect("valid yaml should parse");

        let source = theme_source_from(&config);

        assert_eq!(
            source.file, None,
            "when no theme.file is set, the returned path must be None"
        );
    }

    /// SPEC: `theme.name` loads the built-in of that name, with no file involved.
    #[test]
    fn load_theme_by_name_returns_the_built_in() {
        let theme = named("tokyonight-night")
            .load()
            .expect("tokyonight is built in");
        assert_eq!(theme.name, "tokyonight-night");
    }

    /// SPEC: an unknown `theme.name` is an error that lists what is known, never the default.
    #[test]
    fn load_theme_by_unknown_name_is_an_error_not_the_default() {
        let err = named("nope").load().expect_err("no such built-in");
        assert!(err.to_string().contains("tokyonight-night"), "{err}");
    }

    /// SPEC: naming both a file and a built-in is an error, not a precedence rule.
    #[test]
    fn load_theme_with_both_name_and_file_is_ambiguous() {
        let err = ThemeSource {
            file: Some("/x.yaml".into()),
            name: Some("tokyonight-night".into()),
            mode: None,
        }
        .load()
        .expect_err("two preferences");
        assert!(matches!(err, super::ThemeLoadError::Ambiguous), "{err}");
    }

    /// A complete dark theme file (every core and ANSI token) whose `background` is `bg`. Built
    /// from the token lists so it cannot drift from what `complete` demands.
    fn complete_theme_yaml(bg: &str) -> String {
        let colors: String = tauler::theme::CORE_TOKENS
            .iter()
            .chain(tauler::theme::ANSI_TOKENS)
            .map(|t| {
                let v = if *t == "background" { bg } else { "#000000" };
                format!("  {t}: \"{v}\"\n")
            })
            .collect();
        format!("name: t\nmode: dark\ncolors:\n{colors}")
    }

    /// SPEC: a theme file missing tokens does not load, and says which.
    #[test]
    fn load_theme_errors_when_the_file_leaves_tokens_undefined() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("theme.yaml");
        std::fs::write(
            &path,
            "name: t\nmode: dark\ncolors:\n  background: \"#000\"\n",
        )
        .expect("write theme");
        let err = from_file(&path)
            .load()
            .expect_err("an incomplete theme must not load");
        assert!(matches!(err, super::ThemeLoadError::Invalid(_)), "{err}");
        assert!(err.to_string().contains("foreground"), "{err}");
    }

    /// SPEC: every theme the e2e fixtures ship loads — the migration to "complete in both
    /// modes" left none behind. Walks the fixture tree so a new fixture is covered unasked.
    #[test]
    fn every_e2e_fixture_theme_loads() {
        fn themes(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("read fixture dir").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    themes(&path, out);
                } else if path.file_name().is_some_and(|n| n == "theme.yaml") {
                    out.push(path);
                }
            }
        }
        let mut found = Vec::new();
        themes(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tauler-e2e/fixtures"),
            &mut found,
        );
        assert!(found.len() >= 4, "found only {found:?}");
        for path in found {
            from_file(&path)
                .load()
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        }
    }

    fn named(name: &str) -> ThemeSource {
        ThemeSource {
            file: None,
            name: Some(name.to_string()),
            mode: None,
        }
    }

    fn from_file(path: &std::path::Path) -> ThemeSource {
        ThemeSource {
            file: Some(path.to_path_buf()),
            name: None,
            mode: None,
        }
    }

    fn theme_with_dark_bg(bg: &str) -> Theme {
        Theme::from_yaml(&format!(
            "name: t\nmode: dark\ncolors:\n  background: \"{bg}\"\n"
        ))
        .expect("test theme must parse")
    }

    fn dark_background(theme: &Theme) -> Option<String> {
        theme.colors.get("background").cloned()
    }

    /// SPEC: with no theme named, `theme.mode` picks the shipped default for that mode, and
    /// an absent `theme.mode` is dark.
    #[test]
    fn load_theme_with_no_name_picks_the_default_for_the_mode() {
        let source = |mode| ThemeSource {
            file: None,
            name: None,
            mode,
        };
        assert_eq!(source(None).load().unwrap().name, "default-dark");
        assert_eq!(
            source(Some(ThemeMode::Light)).load().unwrap().name,
            "default-light"
        );
    }

    /// SPEC: `theme.mode` overrides the mode a named theme carries, and only the mode: the
    /// colours are the theme's own.
    #[test]
    fn theme_mode_overrides_the_mode_but_not_the_colours() {
        let source = |mode| ThemeSource {
            file: None,
            name: Some("tokyonight-night".into()),
            mode,
        };
        let plain = source(None).load().unwrap();
        let overridden = source(Some(ThemeMode::Light)).load().unwrap();
        assert_eq!(plain.mode, ThemeMode::Dark);
        assert_eq!(overridden.mode, ThemeMode::Light);
        assert_eq!(overridden.colors, plain.colors);
    }

    /// SPEC: `theme.mode` that agrees with the theme changes nothing.
    #[test]
    fn load_theme_whose_mode_matches_theme_mode_loads() {
        let theme = ThemeSource {
            file: None,
            name: Some("tokyonight-day".into()),
            mode: Some(ThemeMode::Light),
        }
        .load()
        .unwrap();
        assert_eq!(theme.mode, ThemeMode::Light);
    }

    /// Claim: a theme.file that cannot be read is an error. Falling back to the default palette
    /// renders a bar that looks deliberate in the wrong colours, so the caller has to be told.
    #[test]
    fn load_theme_errors_when_the_file_cannot_be_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("nowhere.yaml");

        let err = from_file(&missing)
            .load()
            .expect_err("an unreadable theme file must not load");

        assert!(
            err.to_string().contains(&missing.display().to_string()),
            "the error must name the path that failed, got: {err}"
        );
    }

    /// Claim: a theme.file that is not valid YAML is an error for the same reason an unreadable
    /// one is — a bad indent must not read as a design choice.
    #[test]
    fn load_theme_errors_when_the_file_is_invalid_yaml() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("theme.yaml");
        std::fs::write(&path, "colors:\n dark:\n   - not: a map\n").expect("write theme");

        let err = from_file(&path)
            .load()
            .expect_err("invalid theme YAML must not load");

        assert!(
            err.to_string().contains(&path.display().to_string()),
            "the error must name the path that failed, got: {err}"
        );
    }

    /// Claim: no theme.file at all is not a failure — it is the documented way to ask for the
    /// shipped default. Only a theme the user named and tauler could not honour is an error.
    #[test]
    fn load_theme_returns_the_default_when_no_file_is_configured() {
        let theme = ThemeSource::default()
            .load()
            .expect("no theme.file must not be an error");

        assert_eq!(
            theme.colors,
            Theme::default_theme().colors,
            "with no theme.file the shipped default must be used"
        );
    }

    /// Claim: no layout file at all is not a crash — it draws nothing, the same way a missing
    /// `layout.jsx` always has. This must stay reachable, not exit(1): a fresh install with
    /// nothing configured yet is a normal state, not an unusable config (docs/adr/0036).
    #[test]
    fn load_layout_or_exit_returns_none_when_no_source_is_detected() {
        assert!(load_layout_or_exit(None).is_none());
    }

    /// Claim: the layout's `ctx` carries the active theme, beside what it already had.
    #[test]
    fn the_layout_context_carries_the_active_theme() {
        let theme = theme_with_dark_bg("#112233");
        let base = serde_json::json!({ "screen_height": 1080 });

        let ctx = super::jsx_ctx_with_theme(&base, &theme);

        assert_eq!(ctx["screen_height"], 1080);
        assert_eq!(ctx["theme"]["name"], serde_json::json!(theme.name));
        assert_eq!(ctx["theme"]["mode"], "dark");
        assert_eq!(ctx["theme"]["colors"]["background"], "#112233");
    }

    /// Claim: a theme.file that breaks while tauler is running leaves the palette already on
    /// screen in place. Startup has no theme to keep and exits; a reload does, and an editor
    /// saving a half-written file must not repaint the bar in the default grey.
    #[test]
    fn theme_after_reload_keeps_the_current_theme_when_the_file_goes_bad() {
        let current = theme_with_dark_bg("#112233");
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("nowhere.yaml");

        let theme = theme_after_reload(&current, from_file(&missing).load(), None);

        assert_eq!(
            dark_background(&theme).as_deref(),
            Some("#112233"),
            "a failed reload must keep the theme already in use, not substitute the default"
        );
    }

    /// Claim: a reload that names a built-in that does not exist keeps the theme on screen, the
    /// same as one whose file is bad — an unknown name is an ordinary typo mid-edit.
    #[test]
    fn theme_after_reload_keeps_the_current_theme_when_the_name_is_unknown() {
        let current = theme_with_dark_bg("#112233");

        let theme = theme_after_reload(&current, named("tokyonihgt-night").load(), None);

        assert_eq!(dark_background(&theme).as_deref(), Some("#112233"));
    }

    /// Claim: the theme that stays takes the new `theme.mode` — only the label changes.
    #[test]
    fn theme_after_reload_applies_a_changed_mode_to_the_theme_it_keeps() {
        let current = theme_with_dark_bg("#112233");
        assert_eq!(current.mode, ThemeMode::Dark);

        let theme = theme_after_reload(
            &current,
            named("no-such-theme").load(),
            Some(ThemeMode::Light),
        );

        assert_eq!(theme.mode, ThemeMode::Light);
        assert_eq!(
            theme.colors, current.colors,
            "the colours are the theme's own"
        );
    }

    /// Claim: a reload that does load replaces the theme, or fixing the file would never take
    /// effect.
    #[test]
    fn theme_after_reload_takes_the_new_theme_when_it_loads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("theme.yaml");
        std::fs::write(&path, complete_theme_yaml("#445566")).expect("write theme");

        let theme = theme_after_reload(
            &theme_with_dark_bg("#112233"),
            from_file(&path).load(),
            None,
        );

        assert_eq!(
            dark_background(&theme).as_deref(),
            Some("#445566"),
            "a successful reload must apply the newly loaded theme"
        );
    }

    /// Claim: when a theme file path is provided, `theme_file_watch_desired` returns a
    /// single-element Vec whose entry has the given path as its key — so the caller can
    /// reconcile a OptativeSet<WatchedPath> to watch that file.
    #[test]
    fn theme_file_watch_desired_with_some_path_returns_single_entry_with_that_path() {
        let path = PathBuf::from("/tmp/my-theme.yaml");
        let desired = theme_file_watch_desired(Some(path.clone()));
        assert_eq!(
            desired.len(),
            1,
            "Some(path) must produce exactly one desired watch entry"
        );
        use tauler::managed_set::Lifecycle;
        assert_eq!(
            desired[0].key(),
            path,
            "the entry's key must be the supplied path"
        );
    }

    /// Claim: when no theme file path is present, `theme_file_watch_desired` returns an
    /// empty Vec — so the caller can reconcile a OptativeSet<WatchedPath> to remove any
    /// previously-registered theme watch.
    #[test]
    fn theme_file_watch_desired_with_none_returns_empty_vec() {
        let desired = theme_file_watch_desired(None);
        assert!(
            desired.is_empty(),
            "None must produce an empty desired set so the old watch is removed"
        );
    }

    /// Claim: a `WatchedPath` survives the file it names being *replaced* more than
    /// once — the pattern `chezmoi apply` and most editors use (write a temp file,
    /// rename it over the original), which swaps the inode every time. A watch bound
    /// to that file's own path gets exactly one more event (an inotify metadata event
    /// as the doomed inode is unlinked), then a `Remove` that drops the watch entirely
    /// — silently deaf to every replace after the first (confirmed with a standalone
    /// probe against the real `notify` crate before writing this). That one-shot
    /// survival is easy to mistake for "it works": this is the bug that made an
    /// already-deployed `RofiTheme.jsx` change not take effect until `layout.op.mdx`
    /// itself was touched. `WatchedPath::enter` watches the file's *parent directory*
    /// instead — its inode never changes underneath it, so the watch keeps reporting
    /// every replace, not just the first.
    #[test]
    fn watched_path_survives_the_watched_file_being_atomically_replaced_twice() {
        use super::{WatchCtx, WatchedPath};
        use tauler::managed_set::Lifecycle;

        // Not `tempfile::tempdir()`: on macOS, FSEvents never fires for paths under
        // the system temp directory at all — not delayed, just absent, for the whole
        // process lifetime (https://github.com/fsnotify/fsnotify/issues/340). Putting
        // the watched directory under the workspace's own `target/` sidesteps that.
        let dir = tempfile::Builder::new()
            .prefix("watched-path-test-")
            .tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target"))
            .expect("tempdir");
        let path = dir.path().join("component.jsx");
        std::fs::write(&path, "before").expect("write initial file");

        let (tx, rx) = mpsc::channel::<PathBuf>();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else { return };
            if !matches!(
                event.kind,
                notify::EventKind::Modify(_) | notify::EventKind::Create(_)
            ) {
                return;
            }
            for p in event.paths {
                let _ = tx.send(p);
            }
        })
        .expect("build watcher");
        let watcher = std::sync::Arc::new(std::sync::Mutex::new(watcher));
        let interesting: super::InterestingPaths = Default::default();
        let mut ctx = WatchCtx {
            watcher,
            interesting: interesting.clone(),
        };

        WatchedPath(path.clone())
            .enter(&mut ctx, &mut ())
            .expect("enter must register the watch");
        assert!(
            interesting.lock().unwrap().contains(&path),
            "enter must record the path as reload-worthy"
        );

        let wait_for_event = |rx: &mpsc::Receiver<PathBuf>| -> bool {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                if let Ok(p) = rx.recv_timeout(std::time::Duration::from_millis(100)) {
                    if p == path {
                        // Drain anything else already queued for this same
                        // replace so it can't be mistaken for the next one.
                        while rx.try_recv().is_ok() {}
                        return true;
                    }
                }
            }
            false
        };

        let atomic_replace = |content: &str| {
            let tmp = dir.path().join("component.jsx.tmp");
            std::fs::write(&tmp, content).expect("write replacement");
            std::fs::rename(&tmp, &path).expect("atomic replace");
        };

        // `watch()` registers the path with the OS asynchronously — it can return
        // before the watcher's background thread has actually started, so a replace
        // fired immediately after can be missed even though the watch is otherwise
        // healthy. That is a startup race, not the inode-churn bug this test exists
        // to catch, so warm the watch up before making it count.
        atomic_replace("warmup");
        assert!(wait_for_event(&rx), "directory watch never became live");

        // Atomic replace, twice: write to a temp file in the same directory, then
        // rename over the original. A watch on `path`'s own inode survives exactly
        // one of these; only a directory-level watch (what `enter` sets up) survives
        // both.
        for (i, content) in ["after-1", "after-2"].into_iter().enumerate() {
            atomic_replace(content);
            assert!(
                wait_for_event(&rx),
                "replace #{} must still be reported — a directory watch must not go \
                 stale after the first replace the way a file-level watch does",
                i + 1
            );
        }
    }

    /// Claim: a path reached through a symlinked ancestor is recorded under its
    /// canonical form, and `exit` removes exactly that entry. FSEvents (macOS)
    /// reports canonical paths, so an entry recorded in symlink form would never
    /// match a reported event and hot reload would silently never fire. inotify
    /// reports the watched form, so this checks the recorded state, which is
    /// observable on every platform.
    #[test]
    fn watched_path_records_the_canonical_path_and_exit_removes_it() {
        use super::{WatchCtx, WatchedPath};
        use tauler::managed_set::Lifecycle;

        let root = tempfile::Builder::new()
            .prefix("watched-path-canon-")
            .tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target"))
            .expect("tempdir");
        let real_dir = root.path().canonicalize().unwrap().join("real");
        std::fs::create_dir(&real_dir).unwrap();
        let link_dir = root.path().join("link");
        std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();
        std::fs::write(real_dir.join("component.jsx"), "x").unwrap();

        let watcher = notify::recommended_watcher(|_: notify::Result<notify::Event>| {})
            .expect("build watcher");
        let interesting: super::InterestingPaths = Default::default();
        let mut ctx = WatchCtx {
            watcher: std::sync::Arc::new(std::sync::Mutex::new(watcher)),
            interesting: interesting.clone(),
        };

        let state = WatchedPath(link_dir.join("component.jsx"))
            .enter(&mut ctx, &mut ())
            .expect("enter must register the watch");
        let canonical = real_dir.join("component.jsx");
        assert_eq!(state, canonical, "state must be the canonical path");
        assert!(
            interesting.lock().unwrap().contains(&canonical),
            "enter must record the canonical path"
        );

        WatchedPath::exit(state, &mut ctx, &mut ()).unwrap();
        assert!(
            interesting.lock().unwrap().is_empty(),
            "exit must remove exactly what enter recorded, leaking nothing"
        );
    }

    // ---- `ctx` across a screen change (issue #980) ----
    //
    // Only `App`'s constructors need a display server, so these drive the real
    // `App::tick` on an `App` built without a presenter thread.

    /// An `App` on a 1280x720 screen at 96 DPI, and the channel ends it is driven by.
    struct TestApp {
        app: super::App,
        events: mpsc::Sender<PresenterEvent>,
        items: mpsc::Sender<((String, Option<String>), String)>,
        _commands: mpsc::Receiver<SurfaceCommand>,
        repaints: mpsc::Receiver<String>,
        _dir: tempfile::TempDir,
    }

    impl TestApp {
        fn new(backend: &'static str, layout: &str) -> Self {
            use std::sync::{Arc, Mutex};
            tauler::init_global_ctx(tauler::config::FontConfig::default());
            let dir = tempfile::tempdir().expect("tempdir");
            std::fs::write(dir.path().join("layout.jsx"), layout).expect("write layout");
            let (events, event_rx) = mpsc::channel();
            let (items, item_rx) = mpsc::channel();
            let (reload_tx, reload_rx) = mpsc::channel();
            let (outputs, _commands, repaints) = test_outputs();
            let (data_loop, handle) = DataLoop::new();
            let watcher = notify::recommended_watcher(|_: notify::Result<notify::Event>| {})
                .expect("build watcher");
            let figures = super::Figures::new(data_loop.notifier());
            #[cfg(target_os = "linux")]
            let (a11y, a11y_rx) = tauler::a11y::A11y::new(data_loop.notifier());
            // As `new_x11` and `new_wayland` have it before the first event.
            let (output_name, ctx_output) = match backend {
                "wayland" => ("", "wayland"),
                _ => ("DP-1", "DP-1"),
            };
            let mut app = super::App {
                theme: Theme::default_theme(),
                config_dir: dir.path().to_path_buf(),
                layout_source: tauler::layout_source::LayoutSource::detect(dir.path()),
                dpr: 1.0,
                dpi: 96.0,
                backend,
                output_name: output_name.to_string(),
                screen_width_logical: 1280,
                screen_height_logical: 720,
                output_map: HashMap::from([(
                    output_name.to_string(),
                    output(output_name, 0, 0, 1280, 720, 1.0),
                )]),
                surfaces: SurfaceSets::new(),
                import_watches: super::OptativeSet::new(),
                theme_file_watch: super::OptativeSet::new(),
                watcher: Arc::new(Mutex::new(watcher)),
                interesting: Default::default(),
                stream_values: Default::default(),
                jsx_evaluator: None,
                layout_js: String::new(),
                state: Default::default(),
                reconciler: None,
                handle,
                jsx_ctx: serde_json::json!({
                    "output": ctx_output, "dpi": 96.0, "screen_width": 1280, "screen_height": 720,
                }),
                item_rx,
                bin_reload_rx: mpsc::channel().1,
                reload_rx,
                fetch_manager: Arc::new(tauler::pkg::fetch_manager::FetchManager::new(reload_tx)),
                pkg_cache_root: dir.path().join("pkg"),
                d3_fetcher: Arc::new(tauler::d3_figure::fetch::Fetcher::offline(
                    dir.path().join("d3"),
                )),
                stop: Default::default(),
                last_tick: Default::default(),
                outputs,
                event_rx,
                module_event_txs: Default::default(),
                capture: None,
                outbox: super::Outbox::new(),
                presenter_thread: None,
                #[cfg(target_os = "linux")]
                a11y,
                #[cfg(target_os = "linux")]
                a11y_rx,
                state_wake: StateWake::new(data_loop.notifier()),
                figures,
                held: None,
                last_eval: None,
            };
            app.initial_load();
            let app = Self {
                app,
                events,
                items,
                _commands,
                repaints,
                _dir: dir,
            };
            assert_eq!(
                app.layout()["data-ctx"],
                serde_json::json!([1280, 720, ctx_output, 96, 640]),
                "precondition: the first load reads the startup ctx"
            );
            app
        }

        /// The primary becomes `primary`, 3840x2160 at scale 2, and one Pass runs.
        fn change_screen(&mut self, primary: &str, dpi: f32) {
            let event = PresenterEvent::OutputsChanged {
                outputs: vec![output(primary, 0, 0, 3840, 2160, 2.0)],
                primary_name: primary.to_string(),
                context_dpr: 2.0,
                context_dpi: dpi,
            };
            self.events.send(event).unwrap();
            self.app.tick();
        }

        /// The surfaces asked to repaint since this was last called.
        ///
        /// Jobs are answered in order, so once a `Now` job is answered every
        /// repaint requested before it has been counted.
        fn repainted(&self) -> Vec<String> {
            let (reply, answered) = mpsc::channel();
            let request = tauler::render::worker::RenderRequest {
                id: "barrier".to_string(),
                content: serde_json::Value::Null,
                width: 1,
                height: 1,
                dpr: 1.0,
                backdrop: None,
                trace: None,
            };
            let job = RenderJob::Now { request, reply };
            self.app.outputs.jobs.send(job).unwrap();
            answered.recv().expect("the stand-in answers");
            self.repaints.try_iter().collect()
        }

        /// The latest eval's layout: what the bar shows.
        fn layout(&self) -> &serde_json::Value {
            &self.app.last_eval.as_ref().expect("an eval").layout
        }
    }

    /// `data-ctx` ends with a value computed from `ctx` when the module loads.
    const CTX_LAYOUT: &str = r#"
import { store } from 'tauler';
const HALF = ctx.screen_width / 2;
const desk = store({ count: 0 });
export default () => {
    const shown = [ctx.screen_width, ctx.screen_height, ctx.output, ctx.dpi, HALF];
    return <root data-ctx={shown} data-load={useStringStream('load')} data-count={desk.count}
        on_click={() => { desk.count += 1; }}>
        <panel id="bar" width={ctx.screen_width} height={30} />
    </root>;
};
"#;

    #[test]
    fn a_screen_change_reaches_every_ctx_field_and_what_a_module_computed_from_it() {
        let mut app = TestApp::new("x11", CTX_LAYOUT);

        app.change_screen("HDMI-1", 192.0);

        assert_eq!(
            app.layout()["data-ctx"],
            serde_json::json!([1920, 1080, "HDMI-1", 192, 960])
        );
        assert_eq!(app.app.dpi, 192.0, "modules are told the new DPI too");
    }

    #[test]
    fn a_screen_change_on_wayland_keeps_the_documented_output_and_dpi() {
        let mut app = TestApp::new("wayland", CTX_LAYOUT);

        app.change_screen("eDP-1", 96.0);

        assert_eq!(
            app.layout()["data-ctx"],
            serde_json::json!([1920, 1080, "wayland", 96, 960])
        );
    }

    /// A screen change is not a reload: Streams are not emptied and Stores are kept.
    #[test]
    fn a_screen_change_keeps_stream_values_and_stores() {
        let mut app = TestApp::new("x11", CTX_LAYOUT);
        let load = (("load".to_string(), None), "0.5".to_string());
        app.items.send(load).unwrap();
        let click = app.layout()["on_click"]["$handler"].as_i64().unwrap();
        let evaluator = app.app.jsx_evaluator.as_ref().unwrap();
        let outcome = evaluator.invoke_handler_outcome(click, &serde_json::Value::Null);
        assert!(outcome.state_changed, "precondition: the handler wrote");

        app.change_screen("HDMI-1", 192.0);

        let layout = app.layout();
        assert_eq!(layout["data-ctx"][0], 1920, "the layout has the new ctx");
        assert_eq!(layout["data-load"], "0.5");
        assert_eq!(layout["data-count"], 1);
    }

    /// The reconciler has its own evaluator, so its Units need the new `ctx` too.
    #[test]
    fn a_screen_change_reaches_the_units() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let unit = r#"
const Width = unit({
    key: (i) => i.name,
    value: (i) => i.px,
    reconciler: optativeSet({ observe: () => [] }),
    enterOne: (i) => { sh`echo ${i.px} >> __LOG__`; },
});
export default"#
            .replace("__LOG__", log.to_str().unwrap());
        let layout = CTX_LAYOUT
            .replace("export default", &unit)
            .replace("<panel", "<Width name=\"w\" px={ctx.screen_width} /><panel");
        let mut app = TestApp::new("x11", &layout);

        app.change_screen("HDMI-1", 192.0);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let seen = std::fs::read_to_string(&log).unwrap_or_default();
            if seen.lines().any(|l| l == "1920") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no Unit saw the new width: {seen:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn a_layout_that_fails_on_the_new_screen_keeps_the_evaluator_in_use() {
        let fail = "if (ctx.screen_width === 1920) throw new Error('no');";
        for (place, before) in [("module", "const HALF"), ("render", "const shown")] {
            let layout = CTX_LAYOUT.replace(before, &format!("{fail}\n{before}"));
            let mut app = TestApp::new("x11", &layout);

            app.change_screen("HDMI-1", 192.0);

            // A later Tick still evaluates, so the bar keeps following its Streams.
            let load = (("load".to_string(), None), "0.5".to_string());
            app.items.send(load).unwrap();
            app.app.tick();
            assert!(app.app.jsx_evaluator.is_some(), "{place}");
            assert_eq!(app.layout()["data-ctx"][0], 1280, "{place}");
            assert_eq!(app.layout()["data-load"], "0.5", "{place}");
        }
    }

    /// A list, then a button that says nothing new when the list grows. Each
    /// Handler writes down which one it is and the row count it was made with.
    const LIST_AND_BUTTON_LAYOUT: &str = r#"
import { store } from 'tauler';
const HALF = ctx.screen_width / 2;
const clicked = store({ by: 'nobody' });
export default () => {
    const n = Number(useStringStream('rows') || 1);
    const rows = Array.from({ length: n }, (_, i) => i + 1);
    const shown = [ctx.screen_width, ctx.screen_height, ctx.output, ctx.dpi, HALF];
    return <root data-ctx={shown} data-clicked={clicked.by}>
        <panel id="list" width={100} height={300}>
            <div>{rows.map((i) =>
                <div on_click={() => { clicked.by = `row ${i} of ${n}`; }}>row {i}</div>)}</div>
        </panel>
        <panel id="button" width={100} height={30}>
            <div style={{ display: 'block', width: '100%', height: '100%' }}
                on_click={() => { clicked.by = `button of ${n}`; }} />
        </panel>
    </root>;
};
"#;

    /// Growing the list renumbers the button's Handler and gives its old number
    /// to a row. The button looks the same, so it is not repainted, and a click
    /// on it still runs its own Handler from the latest Tick.
    #[test]
    fn a_panel_whose_handlers_are_renumbered_is_not_repainted_and_clicks_still_reach_it() {
        let mut app = TestApp::new("x11", LIST_AND_BUTTON_LAYOUT);
        let number = |app: &TestApp| {
            let spec = app.app.surfaces.spec("button").expect("the button panel");
            let content = spec.content.to_string();
            let (_, rest) = content.split_once("\"$handler\":").expect("a Handler");
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u64>().unwrap()
        };
        let old_number = number(&app);
        app.repainted();

        let rows = (("rows".to_string(), None), "3".to_string());
        app.items.send(rows).unwrap();
        app.app.tick();
        let repainted = app.repainted();
        assert_ne!(
            number(&app),
            old_number,
            "precondition: the longer list renumbers the button's Handler"
        );

        let press = tauler::presentation::PointerEvent {
            panel_id: "button".to_string(),
            x: 50.0,
            y: 15.0,
            phys_width: 100,
            phys_height: 30,
            dpr: 1.0,
            phase: tauler::presentation::PointerPhase::Press,
            buttons: 1,
            trace: None,
        };
        app.events.send(PresenterEvent::Pointer(press)).unwrap();
        // The first Pass runs the Handler, the second does the Tick it asked for.
        app.app.tick();
        app.app.tick();
        assert_eq!(
            app.layout()["data-clicked"],
            "button of 3",
            "a click must run the button's own Handler from the latest Tick"
        );

        assert_eq!(
            repainted,
            ["list"],
            "only the list looks different, so only the list must be repainted"
        );
    }
}
