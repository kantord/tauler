use std::collections::HashMap;
use std::sync::mpsc::Sender;

use crate::backdrop::Backdrop;
use crate::layout::html::without_handlers;
use crate::layout::{OutputInfo, Rect, SurfaceKind, SurfaceSpec};
use crate::managed_set::{Lifecycle, OptativeSet, Reconcile, ReconcileErrors};
use crate::presentation::{CommandSender, SurfaceCommand, SurfaceFrame};
use crate::render::worker::{RenderJob, RenderRequest};
use crate::render::ImageStamp;
use crate::trace::Trace;
pub use crate::x11::panel::X11PanelContext;

/// Where a reconciled surface sends its work.
///
/// Two channels, not one. Lifecycle commands must reach the presenter in the
/// order the pipeline decided them — a window has to exist before it moves —
/// while drawing is worth up to 90ms and belongs on the worker. Routing the
/// commands through the worker too would put a `Move` behind whatever it happens
/// to be drawing.
pub struct SurfaceOutputs {
    pub commands: CommandSender,
    pub jobs: Sender<RenderJob>,
    /// The Trace of the input the current Pass answers, if it is being traced.
    /// Set by [`SurfaceSets::reconcile_all`] for the reconcile's duration so
    /// every repaint it requests carries it (ADR 0042); `None` between passes.
    pub trace: Option<Trace>,
}

impl SurfaceOutputs {
    /// Ask for a repaint and carry on. The pixels reach the presenter without
    /// coming back through here, and a newer request for the same surface
    /// replaces this one if it has not been drawn yet.
    fn repaint(&self, request: RenderRequest) -> Result<(), anyhow::Error> {
        self.jobs
            .send(RenderJob::Repaint(request))
            .map_err(|e| anyhow::anyhow!("render worker is gone: {e}"))
    }

    /// Tell the worker a target is gone, so it stops remembering one.
    fn forget(&self, id: &str) {
        let _ = self.jobs.send(RenderJob::Forget { id: id.to_string() });
    }

    /// Read part of the wallpaper on `output` back from the display and wait for it.
    ///
    /// The presenter applies commands in order, so this sees the last wallpaper sent.
    /// `None` if the backend cannot read it or the presenter is gone.
    fn read_wallpaper(&self, output: &str, region: Rect) -> Option<Vec<u8>> {
        let (reply, pixels) = std::sync::mpsc::channel();
        self.commands
            .send(SurfaceCommand::ReadWallpaper {
                output: output.to_string(),
                region,
                reply,
            })
            .ok()?;
        pixels.recv().ok()?
    }

    /// Draw now and wait for the pixels.
    ///
    /// For the frames the pipeline cannot proceed without: a window needs a
    /// picture before it can be created, a resize has to land with one, and a
    /// wallpaper has to be recorded before the panels that sample it are
    /// cropped against it. Blocking here is what the tick thread did anyway when
    /// it drew these itself — the difference is that now there is one rasterizer
    /// and therefore one cache.
    fn render_now(&self, request: RenderRequest) -> Result<SurfaceFrame, anyhow::Error> {
        let (reply, frames) = std::sync::mpsc::channel();
        self.jobs
            .send(RenderJob::Now { request, reply })
            .map_err(|e| anyhow::anyhow!("render worker is gone: {e}"))?;
        frames
            .recv()
            .map_err(|e| anyhow::anyhow!("render worker dropped the job: {e}"))
    }
}

/// The physical size a spec rasterizes at.
fn phys_size(spec: &SurfaceSpec) -> (u32, u32) {
    (
        (spec.width as f32 * spec.dpr).round() as u32,
        (spec.height as f32 * spec.dpr).round() as u32,
    )
}

/// Everything the render worker needs to draw `spec` over `backdrop`.
fn request_over(
    spec: &SurfaceSpec,
    backdrop: Option<Backdrop>,
    trace: Option<&Trace>,
) -> RenderRequest {
    let (width, height) = phys_size(spec);
    RenderRequest {
        id: spec.id.clone(),
        content: spec.content.clone(),
        width,
        height,
        dpr: spec.dpr,
        backdrop,
        trace: trace.cloned(),
    }
}

/// [`request_over`] the wallpaper `spec` covers, and the generation of that
/// wallpaper, or 0 for none.
///
/// The crop happens here, on the tick thread, rather than in the worker: it is
/// what `SurfaceState.backdrop` records, and a worker cropping for itself could
/// draw against a wallpaper newer than the one the pipeline believes it drew
/// against. A crop already kept costs a refcount bump. Otherwise this waits for the
/// pixels, which at worst means drawing the wallpaper again. See
/// [`crate::backdrop`].
fn request_for(
    spec: &SurfaceSpec,
    output: &SurfaceOutputs,
    trace: Option<&Trace>,
) -> (RenderRequest, u64) {
    let backdrop = crate::backdrop::crop_or_fetch(
        spec,
        phys_size(spec),
        |name, region| output.read_wallpaper(name, region),
        |wallpaper| {
            let frame = output.render_now(request_over(wallpaper, None, None));
            Some(frame.ok()?.pixels)
        },
    );
    let generation = backdrop.as_ref().map(|b| b.generation).unwrap_or(0);
    (request_over(spec, backdrop, trace), generation)
}

/// Draw `spec` on the worker and wait for the pixels.
///
/// Panels sample the wallpaper they cover, so a wallpaper's frame is recorded the
/// moment it is drawn. The caller is blocked here until then, so the panels
/// reconciled next sample this frame. See [`crate::backdrop`].
///
/// Returns the backdrop generation the frame was drawn against so the caller can
/// store it: that is the only record of *which* wallpaper these pixels show.
fn render_now(
    spec: &SurfaceSpec,
    output: &SurfaceOutputs,
) -> Result<(SurfaceFrame, u64), anyhow::Error> {
    let (request, generation) = request_for(spec, output, None);
    let frame = output.render_now(request)?;
    if spec.kind == SurfaceKind::Wallpaper {
        crate::backdrop::record_wallpaper(spec, &frame.pixels, frame.width, frame.height);
    }
    Ok((frame, generation))
}

/// What the pipeline remembers about a surface between ticks.
///
/// The spec alone is not enough: a wallpaper moving under an otherwise-unchanged
/// panel changes nothing in that panel's spec, so `backdrop` records which
/// wallpaper frame the last emitted picture actually shows. Likewise, an
/// anchored panel's spec carries no absolute position at all — `output_rect`
/// records the resolved Screen geometry it was last placed against, so a
/// correction arriving from RandR *after* the panel already exists is visible
/// to the diff (issue #537). And a D3Figure's Picture arriving or a missing image
/// file loading changes nothing in the spec either — the content names the same
/// src before and after — so `images` records the [`ImageStamp`] of the content
/// as last drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceState {
    pub spec: SurfaceSpec,
    backdrop: u64,
    output_rect: Option<Rect>,
    images: ImageStamp,
}

/// The rect of the Screen a spec resolves to, or `None` if that Screen isn't
/// (or is no longer) in the map — e.g. a display unplugged since the last tick.
fn resolve_output_rect(spec: &SurfaceSpec, ctx: &HashMap<String, OutputInfo>) -> Option<Rect> {
    spec.output
        .as_deref()
        .and_then(|name| ctx.get(name))
        .map(|o| o.rect())
}

// ---------------------------------------------------------------------------
// Surface — pipeline-side tracker of the desired <panel> / <wallpaper> set.
// Emits typed SurfaceCommand messages on lifecycle transitions; does NOT call
// DisplayManager methods directly. The presenter (src/presentation) applies the
// commands to an actual backend.
// ---------------------------------------------------------------------------

pub struct Surface(pub SurfaceSpec);

impl std::fmt::Display for Surface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0.id)
    }
}

impl Lifecycle for Surface {
    type Key = String;
    /// The pipeline tracks the last-reconciled spec so reconcile_self can diff
    /// and emit Move/Resize commands only when something actually changed.
    type State = SurfaceState;
    /// The current Screen map, so `reconcile_self` can tell whether a panel's
    /// *resolved* position changed even when its declared spec didn't — the
    /// single place that decides "should this panel move" (issue #537).
    type Context = HashMap<String, OutputInfo>;
    type Output = SurfaceOutputs;
    type Error = anyhow::Error;

    fn key(&self) -> String {
        self.0.id.clone()
    }

    fn display_name(&self) -> String {
        self.0.id.clone()
    }

    fn enter(
        self,
        ctx: &mut HashMap<String, OutputInfo>,
        output: &mut SurfaceOutputs,
    ) -> Result<SurfaceState, anyhow::Error> {
        let images = crate::render::image_stamp(&self.0.content);
        let (frame, backdrop) = render_now(&self.0, output)?;
        output.commands.send(match self.0.kind {
            SurfaceKind::Panel => SurfaceCommand::Create {
                spec: self.0.clone(),
                frame,
            },
            SurfaceKind::Wallpaper => SurfaceCommand::PaintWallpaper {
                spec: self.0.clone(),
                frame,
            },
        })?;
        let output_rect = resolve_output_rect(&self.0, ctx);
        Ok(SurfaceState {
            spec: self.0,
            backdrop,
            output_rect,
            images,
        })
    }

    fn reconcile_self(
        self,
        state: &mut SurfaceState,
        ctx: &mut HashMap<String, OutputInfo>,
        output: &mut SurfaceOutputs,
    ) -> Result<(), anyhow::Error> {
        let new = self.0;
        // New handlers alone are no reason to draw. Storing them here means the
        // checks below see no content change, while a press, which is hit-tested
        // against the stored content, still runs the latest handler. The plain
        // comparison goes first so an unchanged panel copies nothing.
        if new.content != state.spec.content
            && without_handlers(&new.content) == without_handlers(&state.spec.content)
        {
            state.spec.content = new.content.clone();
        }
        let new_output_rect = resolve_output_rect(&new, ctx);
        // Read before any render, as in `enter`: the frame is never older than
        // the stamp recorded for it. A Picture or image file the content names
        // arriving is invisible to the spec diff, so the stamp is diffed too.
        let images = crate::render::image_stamp(&new.content);
        let images_changed = images != state.images;
        state.images = images;
        // A wallpaper has no window to move or resize, and re-painting is the
        // same operation as first painting — so any change at all is one command.
        if new.kind == SurfaceKind::Wallpaper {
            if new != state.spec || images_changed {
                if new.output != state.spec.output {
                    // Panels on the output it left must stop showing it.
                    crate::backdrop::forget(&state.spec);
                }
                let (frame, backdrop) = render_now(&new, output)?;
                output.commands.send(SurfaceCommand::PaintWallpaper {
                    spec: new.clone(),
                    frame,
                })?;
                state.backdrop = backdrop;
            }
            state.spec = new;
            state.output_rect = new_output_rect;
            return Ok(());
        }
        let (phys_w, phys_h) = phys_size(&new);
        let (state_phys_w, state_phys_h) = phys_size(&state.spec);
        let phys_dims_changed = phys_w != state_phys_w || phys_h != state_phys_h;
        // `new_output_rect != state.output_rect` is what makes an anchored
        // panel's *resolved* geometry part of this diff at all — a corrected
        // RandR reading arriving after the panel already exists otherwise has
        // no declared-spec field to show up in (issue #537).
        let pos_changed = new.x != state.spec.x
            || new.y != state.spec.y
            || new.anchor != state.spec.anchor
            || new.output != state.spec.output
            || new_output_rect != state.output_rect;
        // The wallpaper behind this panel is invisible to a spec diff, so ask the
        // registry directly. Wallpapers reconcile before panels (see
        // [`SurfaceSets`]), so this already reflects the current tick.
        let backdrop_changed = crate::backdrop::generation_for(&new) != state.backdrop;
        let render_changed = new.content != state.spec.content
            || new.dpr != state.spec.dpr
            || backdrop_changed
            || images_changed;

        if phys_dims_changed {
            let (frame, backdrop) = render_now(&new, output)?;
            output.commands.send(SurfaceCommand::Resize {
                spec: new.clone(),
                frame,
            })?;
            output.commands.send(SurfaceCommand::Move(new.clone()))?;
            state.backdrop = backdrop;
        } else {
            if pos_changed {
                output.commands.send(SurfaceCommand::Move(new.clone()))?;
            }
            if render_changed {
                // Off to the worker: the pixels arrive as an UpdatePicture the
                // worker sends itself. The request is guaranteed to be drawn or
                // replaced by a newer one for this panel, so recording the
                // generation now is not getting ahead of anything.
                let (request, backdrop) = request_for(&new, output, output.trace.as_ref());
                output.repaint(request)?;
                state.backdrop = backdrop;
            }
        }
        state.spec = new;
        state.output_rect = new_output_rect;
        Ok(())
    }

    fn exit(
        state: SurfaceState,
        _ctx: &mut HashMap<String, OutputInfo>,
        output: &mut SurfaceOutputs,
    ) -> Result<(), anyhow::Error> {
        crate::backdrop::forget(&state.spec);
        output.forget(&state.spec.id);
        let _ = output
            .commands
            .send(SurfaceCommand::Delete { id: state.spec.id });
        Ok(())
    }
}

/// The surface pipeline's reconciled sets, kept apart so wallpapers always
/// reconcile before the panels that sample them.
///
/// One set cannot express this. `OptativeSet::reconcile` dedups the desired
/// items into a `HashMap` and iterates its keys, so the order specs are handed
/// in is discarded outright; and it runs `update_existing` fully before
/// `enter_new`, so a newly added wallpaper would render after every
/// pre-existing panel however the input was sorted. Two sets make the ordering
/// structural instead of incidental.
#[derive(Default)]
pub struct SurfaceSets {
    wallpapers: OptativeSet<Surface>,
    panels: OptativeSet<Surface>,
}

impl SurfaceSets {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reconcile the whole desired surface set: wallpapers, then panels.
    ///
    /// `output_map` is threaded through as reconcile context so an anchored
    /// panel's *resolved* geometry — not just its declared spec — is part of
    /// what `reconcile_self` diffs (issue #537).
    ///
    /// `trace` is the Trace of the input this Pass answers, if any; every
    /// repaint the reconcile requests carries a copy (ADR 0042).
    pub fn reconcile_all(
        &mut self,
        specs: Vec<SurfaceSpec>,
        output_map: &mut HashMap<String, OutputInfo>,
        output: &mut SurfaceOutputs,
        trace: Option<Trace>,
    ) -> ReconcileErrors<String, anyhow::Error> {
        let (wallpapers, panels): (Vec<_>, Vec<_>) = specs
            .into_iter()
            .partition(|s| s.kind == SurfaceKind::Wallpaper);
        output.trace = trace;
        let mut errors =
            self.wallpapers
                .reconcile(wallpapers.into_iter().map(Surface), output_map, output);
        errors.extend(
            self.panels
                .reconcile(panels.into_iter().map(Surface), output_map, output),
        );
        output.trace = None;
        errors
    }

    /// Tear every surface down. Panels first: they are what the user sees, and a
    /// wallpaper outliving them by a moment is less jarring than the reverse.
    ///
    /// `exit` never reads reconcile context, so an empty map is fine here.
    pub fn clear(&mut self, output: &mut SurfaceOutputs) -> ReconcileErrors<String, anyhow::Error> {
        let mut ctx = HashMap::new();
        let mut errors = self.panels.reconcile(vec![], &mut ctx, output);
        errors.extend(self.wallpapers.reconcile(vec![], &mut ctx, output));
        errors
    }

    /// Drop `id` from the store without running `exit`, because the window it
    /// described is already gone — something other than tauler destroyed it
    /// (issue #452). The next [`reconcile_all`](Self::reconcile_all) then sees
    /// the surface as new and runs `enter` again, which creates it afresh.
    ///
    /// `OptativeSet` has no removal, so the set is rebuilt without the key.
    pub fn forget(&mut self, id: &str) {
        let key = id.to_string();
        for set in [&mut self.wallpapers, &mut self.panels] {
            if set.get(&key).is_some() {
                *set = OptativeSet::with_initial_state(
                    set.iter()
                        .filter(|(k, _)| **k != key)
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect::<Vec<_>>(),
                );
            }
        }
    }

    /// The last-reconciled spec for `id`, whichever set holds it.
    pub fn spec(&self, id: &str) -> Option<&SurfaceSpec> {
        let key = id.to_string();
        self.panels
            .get(&key)
            .or_else(|| self.wallpapers.get(&key))
            .map(|s| &s.spec)
    }

    /// Every panel's current spec, for consumers that iterate the whole set (a11y).
    pub fn panel_specs(&self) -> Vec<SurfaceSpec> {
        self.panels.iter().map(|(_, s)| s.spec.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{resolve_output_rect, Surface, SurfaceOutputs, SurfaceSets, SurfaceState};
    use crate::backdrop::Backdrop;
    use crate::layout::{Rect, SurfaceSpec};
    use crate::managed_set::Lifecycle;
    use crate::presentation::{SurfaceCommand, SurfaceFrame};
    use crate::render::worker::{RenderJob, RenderRequest};
    use std::collections::HashMap;
    use std::sync::Arc;

    /// A surface a `Now` job drew: its id and the generation of its backdrop, if any.
    type Drawn = (String, Option<u64>);

    /// The commands a reconcile sent, less the wallpaper reads.
    ///
    /// They cross the stand-in presenter's thread on their way here, so
    /// [`Commands::try_iter`] first waits for that thread to catch up.
    struct Commands {
        to_presenter: std::sync::mpsc::Sender<SurfaceCommand>,
        passed_on: std::sync::mpsc::Receiver<SurfaceCommand>,
    }

    /// The output of the read [`Commands::try_iter`] waits on. No test names it.
    const CATCH_UP: &str = "catch-up";

    impl Commands {
        /// Every command sent before this call.
        fn try_iter(&self) -> std::sync::mpsc::TryIter<'_, SurfaceCommand> {
            // Commands are handled in order, so once this read is answered, all
            // that were sent before it have been passed on.
            let (reply, caught_up) = std::sync::mpsc::channel();
            self.to_presenter
                .send(SurfaceCommand::ReadWallpaper {
                    output: CATCH_UP.into(),
                    region: Rect {
                        x: 0,
                        y: 0,
                        width: 0,
                        height: 0,
                    },
                    reply,
                })
                .expect("the stand-in presenter is running");
            let _ = caught_up.recv();
            self.passed_on.try_iter()
        }
    }

    /// Outputs wired to stand-ins for the worker and the presenter, plus the
    /// receiving ends.
    struct TestOutputs {
        outputs: SurfaceOutputs,
        commands: Commands,
        repaints: std::sync::mpsc::Receiver<RenderRequest>,
        /// The surfaces drawn by a `Now` job.
        drawn: std::sync::mpsc::Receiver<Drawn>,
        /// The backdrops those surfaces were drawn over.
        backdrops: std::sync::mpsc::Receiver<Backdrop>,
        /// The wallpaper reads asked of the presenter: output and region.
        reads: std::sync::mpsc::Receiver<(String, Rect)>,
    }

    #[allow(clippy::type_complexity)]
    fn test_outputs() -> (
        SurfaceOutputs,
        Commands,
        std::sync::mpsc::Receiver<RenderRequest>,
    ) {
        let (outputs, commands, repaints, _drawn) = test_outputs_with_drawn();
        (outputs, commands, repaints)
    }

    /// [`test_outputs`], plus the surfaces drawn by a `Now` job.
    #[allow(clippy::type_complexity)]
    fn test_outputs_with_drawn() -> (
        SurfaceOutputs,
        Commands,
        std::sync::mpsc::Receiver<RenderRequest>,
        std::sync::mpsc::Receiver<Drawn>,
    ) {
        let t = test_outputs_reading(|_| None);
        (t.outputs, t.commands, t.repaints, t.drawn)
    }

    /// Outputs whose stand-in presenter answers a wallpaper read with `read`.
    ///
    /// The stand-in worker answers a `Now` job with a blank frame of the right size
    /// and hands every repaint request to the test instead of drawing it. What these
    /// tests are about is which surface asks for what, so real pixels would only
    /// make them slower and drag the font stack in.
    ///
    /// Draws and reads are logged before their reply, so after a reconcile
    /// `try_iter` has them all. The stand-ins keep no frame, so a test that drops
    /// its commands drops the frames too.
    fn test_outputs_reading(
        mut read: impl FnMut(Rect) -> Option<Vec<u8>> + Send + 'static,
    ) -> TestOutputs {
        let (commands, command_rx) = std::sync::mpsc::channel::<SurfaceCommand>();
        let (pass_on, passed_on) = std::sync::mpsc::channel::<SurfaceCommand>();
        let (log_read, reads) = std::sync::mpsc::channel();
        let to_presenter = commands.clone();
        // A reconcile waits for the answer to a read, so it comes from a thread.
        std::thread::spawn(move || {
            for command in command_rx {
                match command {
                    SurfaceCommand::ReadWallpaper { output, reply, .. } if output == CATCH_UP => {
                        let _ = reply.send(None);
                    }
                    SurfaceCommand::ReadWallpaper {
                        output,
                        region,
                        reply,
                    } => {
                        let _ = log_read.send((output, region));
                        let _ = reply.send(read(region));
                    }
                    other => {
                        let _ = pass_on.send(other);
                    }
                }
            }
        });

        let (jobs, job_rx) = std::sync::mpsc::channel::<RenderJob>();
        let (repaints, repaint_rx) = std::sync::mpsc::channel::<RenderRequest>();
        let (drawn, drawn_rx) = std::sync::mpsc::channel::<Drawn>();
        let (backdrops, backdrop_rx) = std::sync::mpsc::channel::<Backdrop>();
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                match job {
                    RenderJob::Now { request, reply } => {
                        let generation = request.backdrop.as_ref().map(|b| b.generation);
                        let _ = drawn.send((request.id.clone(), generation));
                        if let Some(backdrop) = request.backdrop {
                            let _ = backdrops.send(backdrop);
                        }
                        let _ = reply.send(SurfaceFrame {
                            pixels: Arc::new(vec![
                                0u8;
                                (request.width * request.height * 4) as usize
                            ]),
                            width: request.width,
                            height: request.height,
                            trace: None,
                        });
                    }
                    RenderJob::Repaint(request) => {
                        let _ = repaints.send(request);
                    }
                    RenderJob::Forget { .. }
                    | RenderJob::FontsChanged
                    | RenderJob::FrameCacheLimit { .. } => {}
                }
            }
        });
        TestOutputs {
            outputs: SurfaceOutputs {
                commands: commands.into(),
                jobs,
                trace: None,
            },
            commands: Commands {
                to_presenter,
                passed_on,
            },
            repaints: repaint_rx,
            drawn: drawn_rx,
            backdrops: backdrop_rx,
            reads,
        }
    }

    /// The repaints the stand-in has forwarded, waiting briefly for the first.
    ///
    /// Repaints cross a thread on their way to the worker, so `try_iter` alone
    /// races the hop.
    fn repaints_of(rx: &std::sync::mpsc::Receiver<RenderRequest>) -> Vec<RenderRequest> {
        let mut out = Vec::new();
        if let Ok(first) = rx.recv_timeout(std::time::Duration::from_secs(2)) {
            out.push(first);
            out.extend(rx.try_iter());
        }
        out
    }

    /// A tracked surface as it looks before any wallpaper exists behind it,
    /// with no resolved Screen rect recorded yet.
    fn make_state(spec: SurfaceSpec) -> SurfaceState {
        SurfaceState {
            images: crate::render::image_stamp(&spec.content),
            spec,
            backdrop: 0,
            output_rect: None,
        }
    }

    /// A tracked surface as it would look right after `enter` resolved its
    /// Screen rect against `ctx`.
    fn make_state_with_ctx(
        spec: SurfaceSpec,
        ctx: &HashMap<String, crate::layout::OutputInfo>,
    ) -> SurfaceState {
        let output_rect = resolve_output_rect(&spec, ctx);
        SurfaceState {
            images: crate::render::image_stamp(&spec.content),
            spec,
            backdrop: 0,
            output_rect,
        }
    }

    fn make_spec_data(id: &str) -> SurfaceSpec {
        SurfaceSpec {
            kind: crate::layout::SurfaceKind::Panel,
            id: id.to_string(),
            anchor: None,
            width: 100,
            height: 30,
            x: 0,
            y: 0,
            output: None,
            above: false,
            content: serde_json::Value::Null,
            dpr: 1.0,
        }
    }

    #[test]
    fn panel_spec_enter_emits_create_command_and_returns_state() {
        let (mut tx, rx, _repaints) = test_outputs();
        let spec = Surface(make_spec_data("p1"));
        let state = <Surface as Lifecycle>::enter(spec, &mut HashMap::new(), &mut tx)
            .expect("enter should succeed");
        assert_eq!(state.spec.id, "p1", "enter returns the spec data as state");
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            matches!(cmds.as_slice(), [SurfaceCommand::Create { spec: s, .. }] if s.id == "p1"),
            "enter must emit exactly one Create command; got {} commands",
            cmds.len()
        );
    }

    #[test]
    fn panel_spec_reconcile_self_emits_nothing_when_unchanged() {
        let (mut tx, rx, _repaints) = test_outputs();
        let mut state = make_state(make_spec_data("p1"));
        let spec = Surface(make_spec_data("p1"));
        <Surface as Lifecycle>::reconcile_self(spec, &mut state, &mut HashMap::new(), &mut tx)
            .unwrap();
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.is_empty(),
            "reconcile_self must emit no commands when nothing changed; got {}",
            cmds.len()
        );
    }

    #[test]
    fn panel_spec_reconcile_self_emits_resize_when_dimensions_change() {
        let (mut tx, rx, _repaints) = test_outputs();
        let mut state = make_state(make_spec_data("p1"));
        let mut next = make_spec_data("p1");
        next.width = 200;
        let spec = Surface(next);
        <Surface as Lifecycle>::reconcile_self(spec, &mut state, &mut HashMap::new(), &mut tx)
            .unwrap();
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, SurfaceCommand::Resize { spec: s, .. } if s.id == "p1")),
            "reconcile_self must emit Resize when dimensions change"
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, SurfaceCommand::UpdatePicture { .. })),
            "reconcile_self must NOT emit UpdatePicture when dimensions change"
        );
    }

    #[test]
    fn panel_spec_reconcile_self_emits_move_when_position_changes() {
        let (mut tx, rx, _repaints) = test_outputs();
        let mut state = make_state(make_spec_data("p1"));
        let mut next = make_spec_data("p1");
        next.x = 50;
        let spec = Surface(next);
        <Surface as Lifecycle>::reconcile_self(spec, &mut state, &mut HashMap::new(), &mut tx)
            .unwrap();
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, SurfaceCommand::Move(s) if s.id == "p1")),
            "reconcile_self must emit Move when position changes"
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, SurfaceCommand::Resize { .. })),
            "reconcile_self must NOT emit Resize when only position changes"
        );
    }

    /// A content change is a repaint, and a repaint is the worker's job — the
    /// tick thread must not rasterize it. So the change leaves as a request,
    /// and nothing at all goes to the presenter.
    #[test]
    fn panel_spec_reconcile_self_requests_a_repaint_when_only_content_changes() {
        let (mut tx, rx, repaints) = test_outputs();
        let mut state = make_state(make_spec_data("p1"));
        let mut next = make_spec_data("p1");
        next.content = serde_json::json!("hello");
        let spec = Surface(next);
        <Surface as Lifecycle>::reconcile_self(spec, &mut state, &mut HashMap::new(), &mut tx)
            .unwrap();
        let requests = repaints_of(&repaints);
        assert!(
            matches!(requests.as_slice(), [r] if r.id == "p1" && r.content == serde_json::json!("hello")),
            "a content-only change must produce exactly one repaint request carrying the new content; got {}",
            requests.len()
        );
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.is_empty(),
            "the pixels come back from the worker, so the reconciler must send the presenter nothing; got {} commands",
            cmds.len()
        );
    }

    /// A button in a box. `n` numbers its Handlers, as every Tick does afresh.
    fn button(label: &str, n: u64) -> serde_json::Value {
        serde_json::json!({
            "type": "div",
            "children": [{
                "type": "div",
                "on_click": { "$handler": n },
                "on_drag": { "$handler": n + 1 },
                "children": [label]
            }]
        })
    }

    /// Handlers are renumbered by every Tick and never change a pixel, so new
    /// numbers alone are no Repaint. They must still be stored: a click reads
    /// its Handler from the stored content.
    #[test]
    fn panel_spec_reconcile_self_stores_new_handlers_without_requesting_a_repaint() {
        let spec_data = |content: serde_json::Value| {
            let mut spec = make_spec_data("p1");
            spec.content = content;
            spec
        };
        let (mut tx, rx, repaints) = test_outputs();
        let mut state = make_state(spec_data(button("mute", 1)));

        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data(button("mute", 7))),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        assert_eq!(
            state.spec.content,
            button("mute", 7),
            "a click must find the Handlers of the latest Tick"
        );
        assert!(
            repaints
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "only the Handlers changed, so the panel must not be repainted"
        );

        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data(button("unmute", 9))),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        let requests = repaints_of(&repaints);
        assert!(
            matches!(requests.as_slice(), [r] if r.id == "p1"),
            "the text changed along with the Handlers, so the panel must be repainted once; got {}",
            requests.len()
        );
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.is_empty(),
            "neither change is for the presenter; got {} commands",
            cmds.len()
        );
    }

    /// A D3Figure's Picture arriving leaves the content exactly as it was — it
    /// named `tauler:picture/<key>` before and after — yet the panel now looks
    /// different, so it must be drawn again.
    #[test]
    fn panel_spec_reconcile_self_requests_a_repaint_when_only_a_named_picture_changes() {
        let key = "surface-test/repaint-on-picture";
        let content = serde_json::json!({
            "type": "img",
            "src": format!("{}{key}", crate::render::picture::PICTURE_SRC_PREFIX),
            "style": { "width": 10, "height": 10 }
        });
        let spec_data = || {
            let mut spec = make_spec_data("p1");
            spec.content = content.clone();
            spec
        };
        let (mut tx, rx, repaints) = test_outputs();
        let mut state = make_state(spec_data());

        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data()),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        assert!(
            repaints
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "precondition: nothing changed yet, so nothing is repainted"
        );

        crate::render::picture::set_picture(
            key,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#.to_string(),
        );
        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data()),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();

        let requests = repaints_of(&repaints);
        assert!(
            matches!(requests.as_slice(), [r] if r.id == "p1"),
            "the Picture the content names arrived, so the panel must be repainted once; got {}",
            requests.len()
        );
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.is_empty(),
            "a repaint goes to the worker, not the presenter; got {} commands",
            cmds.len()
        );
    }

    /// An image file is named by its path, so the content stays the same when a
    /// missing file appears, yet the panel can now show it.
    #[test]
    fn panel_spec_reconcile_self_requests_a_repaint_when_only_a_named_image_file_loads() {
        crate::render::init_global_ctx(crate::config::FontConfig::default());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("appears.svg");
        let content = serde_json::json!({
            "type": "img",
            "src": path.to_str().unwrap(),
            "style": { "width": 10, "height": 10 }
        });
        let spec_data = || {
            let mut spec = make_spec_data("p1");
            spec.content = content.clone();
            spec
        };
        let (mut tx, rx, repaints) = test_outputs();
        crate::render::preload_layout_images(&content);
        let mut state = make_state(spec_data());

        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data()),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        assert!(
            repaints
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "precondition: the file is still missing, so nothing is repainted"
        );

        std::fs::write(
            &path,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#,
        )
        .unwrap();
        crate::render::preload_layout_images(&content);
        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data()),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        let requests = repaints_of(&repaints);
        assert!(
            matches!(requests.as_slice(), [r] if r.id == "p1"),
            "the image file the content names was loaded, so the panel must be repainted once; got {}",
            requests.len()
        );

        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data()),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        assert!(
            repaints
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "the panel already shows the image, so it must not be repainted again"
        );
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.is_empty(),
            "a repaint goes to the worker, not the presenter; got {} commands",
            cmds.len()
        );
    }

    #[test]
    fn panel_spec_reconcile_self_emits_resize_not_update_picture_when_dpr_changes_phys_dims() {
        // State has dpr=1.0, logical 100x30 → physical 100x30.
        // New spec has dpr=2.0, logical 100x30 → physical 200x60.
        // Physical dims changed, so reconcile_self must emit Resize (not UpdatePicture)
        // and a Move so the presenter can reposition anchored panels.
        let (mut tx, rx, _repaints) = test_outputs();
        let mut state = make_state(make_spec_data("p1"));
        // state starts with dpr=1.0 (default from make_spec_data)
        assert_eq!(state.spec.dpr, 1.0);
        let mut next = make_spec_data("p1");
        next.dpr = 2.0; // logical dims unchanged, but physical dims double
        let spec = Surface(next);
        <Surface as Lifecycle>::reconcile_self(spec, &mut state, &mut HashMap::new(), &mut tx)
            .unwrap();
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, SurfaceCommand::Resize { spec: s, .. } if s.id == "p1")),
            "reconcile_self must emit Resize when DPR change causes physical dims to change; got {:?} command variants",
            cmds.iter()
                .map(|c| match c {
                    SurfaceCommand::Create { .. } => "Create",
                    SurfaceCommand::Move(_) => "Move",
                    SurfaceCommand::Resize { .. } => "Resize",
                    SurfaceCommand::Delete { .. } => "Delete",
                    SurfaceCommand::UpdatePicture { .. } => "UpdatePicture",
                    SurfaceCommand::PaintWallpaper { .. } => "PaintWallpaper",
                    SurfaceCommand::ReadWallpaper { .. } => "ReadWallpaper",
                    SurfaceCommand::Shutdown => "Shutdown",
                })
                .collect::<Vec<_>>()
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, SurfaceCommand::UpdatePicture { .. })),
            "reconcile_self must NOT emit UpdatePicture when physical dims change due to DPR; got {:?} command variants",
            cmds.iter()
                .map(|c| match c {
                    SurfaceCommand::Create { .. } => "Create",
                    SurfaceCommand::Move(_) => "Move",
                    SurfaceCommand::Resize { .. } => "Resize",
                    SurfaceCommand::Delete { .. } => "Delete",
                    SurfaceCommand::UpdatePicture { .. } => "UpdatePicture",
                    SurfaceCommand::PaintWallpaper { .. } => "PaintWallpaper",
                    SurfaceCommand::ReadWallpaper { .. } => "ReadWallpaper",
                    SurfaceCommand::Shutdown => "Shutdown",
                })
                .collect::<Vec<_>>()
        );
        assert!(
            cmds.iter()
                .any(|c| matches!(c, SurfaceCommand::Move(s) if s.id == "p1")),
            "reconcile_self must emit Move after Resize so the presenter can reposition anchored panels; got {:?} command variants",
            cmds.iter()
                .map(|c| match c {
                    SurfaceCommand::Create { .. } => "Create",
                    SurfaceCommand::Move(_) => "Move",
                    SurfaceCommand::Resize { .. } => "Resize",
                    SurfaceCommand::Delete { .. } => "Delete",
                    SurfaceCommand::UpdatePicture { .. } => "UpdatePicture",
                    SurfaceCommand::PaintWallpaper { .. } => "PaintWallpaper",
                    SurfaceCommand::ReadWallpaper { .. } => "ReadWallpaper",
                    SurfaceCommand::Shutdown => "Shutdown",
                })
                .collect::<Vec<_>>()
        );
    }

    fn make_wallpaper_data(id: &str) -> SurfaceSpec {
        SurfaceSpec {
            kind: crate::layout::SurfaceKind::Wallpaper,
            ..make_spec_data(id)
        }
    }

    /// A wallpaper has no window to move or resize — the backend paints it into
    /// the Screen's slice of the desktop background. So *any* change (geometry
    /// included) is just a repaint.
    #[test]
    fn wallpaper_spec_reconcile_self_emits_update_picture_when_geometry_changes() {
        let (mut tx, rx, _repaints) = test_outputs();
        let mut state = make_state(make_wallpaper_data("bg"));
        let mut next = make_wallpaper_data("bg");
        next.width = 200;
        <Surface as Lifecycle>::reconcile_self(
            Surface(next),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter().any(
                |c| matches!(c, SurfaceCommand::PaintWallpaper { spec, .. } if spec.id == "bg")
            ),
            "wallpaper geometry change must emit PaintWallpaper; got {} commands",
            cmds.len()
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, SurfaceCommand::Resize { .. } | SurfaceCommand::Move(_))),
            "wallpaper must never emit Resize or Move — it owns no window"
        );
    }

    /// The wallpaper half of
    /// `panel_spec_reconcile_self_requests_a_repaint_when_only_a_named_picture_changes`:
    /// a wallpaper may show a D3Figure too.
    #[test]
    fn wallpaper_spec_reconcile_self_repaints_when_only_a_named_picture_changes() {
        let key = "surface-test/wallpaper-repaint-on-picture";
        let spec_data = || {
            let mut spec = make_wallpaper_data("picture-bg");
            spec.content = serde_json::json!({
                "type": "img",
                "src": format!("{}{key}", crate::render::picture::PICTURE_SRC_PREFIX),
                "style": { "width": 10, "height": 10 }
            });
            spec
        };
        let (mut tx, rx, _repaints) = test_outputs();
        let mut state = make_state(spec_data());

        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data()),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        assert!(
            rx.try_iter().next().is_none(),
            "precondition: nothing changed yet, so nothing is painted"
        );

        crate::render::picture::set_picture(
            key,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#.to_string(),
        );
        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data()),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();

        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            matches!(
                cmds.as_slice(),
                [SurfaceCommand::PaintWallpaper { spec, .. }] if spec.id == "picture-bg"
            ),
            "the Picture the content names arrived, so the wallpaper must be painted once; got {} commands",
            cmds.len()
        );
    }

    /// The wallpaper half of
    /// `panel_spec_reconcile_self_stores_new_handlers_without_requesting_a_repaint`:
    /// on macOS a wallpaper takes clicks too.
    #[test]
    fn wallpaper_spec_reconcile_self_stores_new_handlers_without_painting() {
        let spec_data = |n: u64| {
            let mut spec = make_wallpaper_data("handler-bg");
            spec.content = button("mute", n);
            spec
        };
        let (mut tx, rx, _repaints) = test_outputs();
        let mut state = make_state(spec_data(1));

        <Surface as Lifecycle>::reconcile_self(
            Surface(spec_data(7)),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        assert_eq!(
            state.spec.content,
            button("mute", 7),
            "a click must find the Handlers of the latest Tick"
        );
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.is_empty(),
            "only the Handlers changed, so the wallpaper must not be painted again; got {} commands",
            cmds.len()
        );
    }

    #[test]
    fn wallpaper_spec_reconcile_self_emits_nothing_when_unchanged() {
        let (mut tx, rx, _repaints) = test_outputs();
        let mut state = make_state(make_wallpaper_data("bg"));
        <Surface as Lifecycle>::reconcile_self(
            Surface(make_wallpaper_data("bg")),
            &mut state,
            &mut HashMap::new(),
            &mut tx,
        )
        .unwrap();
        assert!(
            rx.try_iter().next().is_none(),
            "unchanged wallpaper must emit no commands"
        );
    }

    /// Panel content that samples the wallpaper through an `<img>`.
    fn root_bg_img() -> serde_json::Value {
        serde_json::json!({ "type": "img", "src": crate::backdrop::ROOT_BG_KEY })
    }

    /// How many wallpaper frames were sent, and how many of them are still alive
    /// once the presenter has dropped them.
    fn wallpaper_frames_kept(commands: &Commands) -> (usize, usize) {
        let sent: Vec<_> = commands
            .try_iter()
            .filter_map(|c| match c {
                SurfaceCommand::PaintWallpaper { frame, .. } => Some(Arc::downgrade(&frame.pixels)),
                _ => None,
            })
            .collect();
        let kept = sent.iter().filter(|f| f.upgrade().is_some()).count();
        (sent.len(), kept)
    }

    /// A panel and a wallpaper on `output`. The registry is process-wide, so
    /// each test needs an output of its own.
    fn panel_over_wallpaper(output: &str) -> (SurfaceSpec, SurfaceSpec) {
        let mut panel = make_spec_data(&format!("{output}-panel"));
        panel.output = Some(output.into());
        let mut wallpaper = make_wallpaper_data(&format!("{output}-bg"));
        wallpaper.output = Some(output.into());
        wallpaper.height = 100;
        (panel, wallpaper)
    }

    /// A wallpaper appearing under a panel that did not otherwise change must
    /// repaint that panel — and must paint itself *first*, so the panel samples
    /// this tick's wallpaper rather than the previous one or nothing at all.
    ///
    /// Both halves used to be broken: the panel's spec is byte-identical across
    /// the two ticks, so the diff saw no reason to re-render it; and ordering
    /// leant on a `sort_by_key` that `OptativeSet::reconcile` discards.
    ///
    /// "First" is no longer a position in one command stream — the repaint
    /// leaves on the worker's channel — so the ordering claim is made where it
    /// actually bites: the request carries the crop of the wallpaper painted
    /// this tick, not the nothing that was there before it.
    #[test]
    fn a_new_wallpaper_paints_itself_then_repaints_an_unchanged_panel() {
        let (mut tx, rx, repaints) = test_outputs();
        let mut sets = SurfaceSets::new();

        let mut panel = make_spec_data("p1");
        panel.output = Some("ORDER".into());
        panel.content = root_bg_img();

        // Tick 1: the panel alone, with nothing behind it.
        sets.reconcile_all(vec![panel.clone()], &mut HashMap::new(), &mut tx, None);
        let _ = rx.try_iter().count();

        // Tick 2: the same panel, plus a wallpaper underneath it. The panel is
        // listed first on purpose — ordering must not depend on the input order.
        let mut wallpaper = make_wallpaper_data("bg");
        wallpaper.output = Some("ORDER".into());
        wallpaper.width = 100;
        wallpaper.height = 100;
        sets.reconcile_all(vec![panel, wallpaper], &mut HashMap::new(), &mut tx, None);

        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, SurfaceCommand::PaintWallpaper { .. })),
            "the new wallpaper must be painted"
        );
        let requests = repaints_of(&repaints);
        let repaint = requests.iter().find(|r| r.id == "p1");
        assert!(
            repaint.is_some(),
            "the panel must repaint even though its own spec is unchanged; got {} requests",
            requests.len()
        );
        assert!(
            repaint.unwrap().backdrop.is_some(),
            "the repaint must carry this tick's wallpaper crop — a request built \
             before the wallpaper was painted would carry nothing"
        );
    }

    /// If no panel on the Screen names root-bg, the wallpaper appearing or changing
    /// repaints no panel.
    #[test]
    fn a_wallpaper_no_panel_names_repaints_no_panel() {
        let (mut tx, rx, repaints) = test_outputs();
        let mut sets = SurfaceSets::new();
        let mut ctx = HashMap::new();
        let (panel, mut wallpaper) = panel_over_wallpaper("UNNAMED");

        sets.reconcile_all(vec![panel.clone()], &mut ctx, &mut tx, None);
        // The wallpaper appears, then changes.
        sets.reconcile_all(
            vec![panel.clone(), wallpaper.clone()],
            &mut ctx,
            &mut tx,
            None,
        );
        wallpaper.content = serde_json::json!("changed");
        sets.reconcile_all(vec![panel.clone(), wallpaper], &mut ctx, &mut tx, None);

        let paints = rx
            .try_iter()
            .filter(|c| matches!(c, SurfaceCommand::PaintWallpaper { .. }))
            .count();
        assert_eq!(paints, 2, "the desktop itself still shows both wallpapers");
        assert!(
            repaints
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "the panel does not show the wallpaper, so it must not be repainted"
        );
    }

    /// A panel that starts naming root-bg over an unchanged wallpaper gets the
    /// wallpaper in that very repaint, and the desktop is not painted again.
    #[test]
    fn a_panel_that_starts_naming_root_bg_is_repainted_with_the_unchanged_wallpaper() {
        let (mut tx, rx, repaints) = test_outputs();
        let mut sets = SurfaceSets::new();
        let mut ctx = HashMap::new();
        let (mut panel, wallpaper) = panel_over_wallpaper("STARTS");

        sets.reconcile_all(
            vec![panel.clone(), wallpaper.clone()],
            &mut ctx,
            &mut tx,
            None,
        );
        let _ = rx.try_iter().count();

        panel.content = serde_json::json!({
            "type": "container",
            "style": { "backgroundImage": format!("url({})", crate::backdrop::ROOT_BG_KEY) },
        });
        sets.reconcile_all(vec![panel, wallpaper], &mut ctx, &mut tx, None);

        let requests = repaints_of(&repaints);
        assert!(
            matches!(requests.as_slice(), [r] if r.backdrop.is_some()),
            "expected one repaint carrying the wallpaper; got backdrops {:?}",
            requests
                .iter()
                .map(|r| r.backdrop.is_some())
                .collect::<Vec<_>>()
        );
        assert!(
            !rx.try_iter()
                .any(|c| matches!(c, SurfaceCommand::PaintWallpaper { .. })),
            "the wallpaper did not change, so the desktop must not be painted again"
        );
    }

    /// A 4K frame is 32 MB, so even a wallpaper that a panel shows must not be kept
    /// alive once the backend drops it. The panel has its own slice.
    #[test]
    fn a_wallpaper_a_panel_shows_is_not_kept_alive() {
        let mut t = test_outputs_reading(|region| Some(read_painted(region)));
        let mut sets = SurfaceSets::new();
        let (mut panel, wallpaper) = panel_over_wallpaper("SHOWN");
        panel.content = root_bg_img();

        sets.reconcile_all(
            vec![panel, wallpaper],
            &mut HashMap::new(),
            &mut t.outputs,
            None,
        );

        assert!(
            t.backdrops.try_iter().next().is_some(),
            "precondition: the panel shows the wallpaper"
        );
        assert_eq!(wallpaper_frames_kept(&t.commands), (1, 0));
    }

    /// A panel stops showing a wallpaper that moved to another output or left the
    /// layout.
    #[test]
    fn a_panel_loses_its_backdrop_when_the_wallpaper_leaves_its_output() {
        for leave in ["moved", "deleted"] {
            let output = format!("LEFT-{leave}");
            let (mut tx, _rx, repaints) = test_outputs();
            let mut sets = SurfaceSets::new();
            let mut ctx = HashMap::new();
            let (mut panel, mut wallpaper) = panel_over_wallpaper(&output);
            panel.content = root_bg_img();
            let shown = vec![panel.clone(), wallpaper.clone()];
            sets.reconcile_all(shown, &mut ctx, &mut tx, None);

            wallpaper.output = Some(format!("{output}-elsewhere"));
            let mut left = vec![panel, wallpaper];
            if leave == "deleted" {
                left.pop();
            }
            sets.reconcile_all(left, &mut ctx, &mut tx, None);

            let requests = repaints_of(&repaints);
            assert!(
                matches!(requests.as_slice(), [r] if r.backdrop.is_none()),
                "{leave}: expected one repaint without a backdrop, got {}",
                requests.len()
            );
        }
    }

    /// The Wayland and macOS backends keep a wallpaper's frame while it is on
    /// screen, so a popup opening over it can sample that frame. The wallpaper is
    /// not drawn again, and reopening the popup finds the same generation, which is
    /// what lets its cached frame be used.
    #[test]
    fn a_popup_over_a_wallpaper_whose_frame_is_kept_does_not_draw_the_wallpaper_again() {
        let (mut tx, rx, _repaints, drawn) = test_outputs_with_drawn();
        let mut sets = SurfaceSets::new();
        let mut ctx = HashMap::new();
        let (mut popup, wallpaper) = panel_over_wallpaper("KEPT");
        popup.content = root_bg_img();

        sets.reconcile_all(vec![wallpaper.clone()], &mut ctx, &mut tx, None);
        // What those backends do: hold on to the frame they were given.
        let _on_screen = rx
            .try_iter()
            .find_map(|c| match c {
                SurfaceCommand::PaintWallpaper { frame, .. } => Some(frame),
                _ => None,
            })
            .expect("precondition: the wallpaper is painted");
        let _ = drawn.try_iter().count();

        let mut drawn_after = |specs: Vec<SurfaceSpec>| {
            sets.reconcile_all(specs, &mut ctx, &mut tx, None);
            drawn.try_iter().collect::<Vec<Drawn>>()
        };

        let opened = drawn_after(vec![popup.clone(), wallpaper.clone()]);
        assert!(
            matches!(opened.as_slice(), [(id, Some(_))] if *id == popup.id),
            "only the popup must be drawn, with a backdrop; got {opened:?}"
        );
        assert_eq!(
            drawn_after(vec![wallpaper.clone()]),
            vec![],
            "closing the popup draws nothing"
        );
        assert_eq!(
            drawn_after(vec![popup, wallpaper]),
            opened,
            "reopening must draw only the popup, over the same generation"
        );
    }

    /// With no frame left to sample and none to read back from the display, the
    /// wallpaper is drawn again so the popup still gets its backdrop.
    #[test]
    fn a_popup_over_a_wallpaper_whose_frame_is_gone_draws_the_wallpaper_again() {
        let (mut tx, rx, _repaints, drawn) = test_outputs_with_drawn();
        let mut sets = SurfaceSets::new();
        let mut ctx = HashMap::new();
        let (mut popup, wallpaper) = panel_over_wallpaper("GONE");
        popup.content = root_bg_img();

        sets.reconcile_all(vec![wallpaper.clone()], &mut ctx, &mut tx, None);
        // Counting the commands drops them, and the frame with them.
        let _ = rx.try_iter().count();
        let _ = drawn.try_iter().count();

        sets.reconcile_all(
            vec![popup.clone(), wallpaper.clone()],
            &mut ctx,
            &mut tx,
            None,
        );
        let opened: Vec<Drawn> = drawn.try_iter().collect();
        assert!(
            matches!(
                opened.as_slice(),
                [(first, None), (second, Some(_))]
                    if *first == wallpaper.id && *second == popup.id
            ),
            "expected the wallpaper, then the popup with a backdrop; got {opened:?}"
        );
    }

    /// The colour of the pixel at `(x, y)` on the painted wallpaper, as RGB.
    fn painted_rgb(x: i32, y: i32) -> [u8; 3] {
        [255 - x as u8, y as u8, x as u8]
    }

    /// What a presenter that can read the painted wallpaper answers for `region`.
    fn read_painted(region: Rect) -> Vec<u8> {
        let (x0, y0) = (region.x as i32, region.y as i32);
        (y0..y0 + region.height as i32)
            .flat_map(|y| (x0..x0 + region.width as i32).map(move |x| painted_rgb(x, y)))
            // The fourth byte is unused, so it must not end up as the alpha.
            .flat_map(|[r, g, b]| [b, g, r, 7])
            .collect()
    }

    /// A backdrop's pixels, as RGBA.
    fn backdrop_pixels(backdrop: &Backdrop) -> &[u8] {
        match &backdrop.image {
            takumi::prelude::ImageSource::Bitmap(bitmap) => bitmap.data(),
            _ => panic!("a backdrop is a bitmap"),
        }
    }

    /// The X11 backend drops a wallpaper's frame once it is on the display. A popup
    /// opening over it gets its slice read back from there, so the wallpaper is not
    /// drawn again.
    #[test]
    fn a_popup_over_a_wallpaper_whose_frame_is_gone_reads_its_slice_back() {
        let mut t = test_outputs_reading(|region| Some(read_painted(region)));
        let mut sets = SurfaceSets::new();
        let mut ctx = HashMap::new();
        let (mut popup, mut wallpaper) = panel_over_wallpaper("READ");
        popup.content = root_bg_img();
        // Away from the origin and at 2x, so the region can only be right if it is
        // in physical pixels and relative to the wallpaper.
        (wallpaper.x, wallpaper.y, wallpaper.dpr) = (1920, 10, 2.0);
        (popup.x, popup.y, popup.dpr) = (20, 35, 2.0);
        (popup.width, popup.height) = (40, 30);
        let region = Rect {
            x: 40,
            y: 70,
            width: 80,
            height: 60,
        };

        sets.reconcile_all(vec![wallpaper.clone()], &mut ctx, &mut t.outputs, None);
        // Counting the commands drops them, and the frame with them.
        let _ = t.commands.try_iter().count();
        let _ = t.drawn.try_iter().count();

        let mut drawn_after = |specs: Vec<SurfaceSpec>| {
            sets.reconcile_all(specs, &mut ctx, &mut t.outputs, None);
            t.drawn.try_iter().collect::<Vec<Drawn>>()
        };

        let opened = drawn_after(vec![popup.clone(), wallpaper.clone()]);
        assert!(
            matches!(opened.as_slice(), [(id, Some(_))] if *id == popup.id),
            "only the popup must be drawn, with a backdrop; got {opened:?}"
        );
        assert_eq!(
            t.reads.try_iter().collect::<Vec<_>>(),
            vec![("READ".to_string(), region)],
            "only the popup's slice must be read"
        );
        let expected: Vec<u8> = read_painted(region)
            .chunks(4)
            .flat_map(|p| [p[2], p[1], p[0], 0xFF])
            .collect();
        let backdrop = t.backdrops.try_iter().next().expect("the popup has one");
        assert!(
            backdrop_pixels(&backdrop) == expected,
            "the backdrop must hold the pixels read back"
        );

        assert_eq!(
            drawn_after(vec![wallpaper.clone()]),
            vec![],
            "closing the popup draws nothing"
        );
        assert_eq!(
            drawn_after(vec![popup, wallpaper]),
            opened,
            "reopening must draw only the popup, over the same generation"
        );
    }

    /// If the slice cannot be read back, the wallpaper is drawn again, once. It is
    /// the picture already on the desktop, so it keeps its generation.
    #[test]
    fn a_wallpaper_drawn_again_because_it_cannot_be_read_keeps_its_generation() {
        let mut t = test_outputs_reading(|_| None);
        let mut sets = SurfaceSets::new();
        let mut ctx = HashMap::new();
        let (mut popup, wallpaper) = panel_over_wallpaper("UNREADABLE");
        popup.content = root_bg_img();

        sets.reconcile_all(vec![wallpaper.clone()], &mut ctx, &mut t.outputs, None);
        let _ = t.commands.try_iter().count();
        let _ = t.drawn.try_iter().count();

        let mut drawn_after = |specs: Vec<SurfaceSpec>| {
            sets.reconcile_all(specs, &mut ctx, &mut t.outputs, None);
            t.drawn.try_iter().collect::<Vec<Drawn>>()
        };

        let open = vec![popup.clone(), wallpaper.clone()];
        let opened = drawn_after(open.clone());
        assert!(
            matches!(
                opened.as_slice(),
                [(first, None), (second, Some(_))]
                    if *first == wallpaper.id && *second == popup.id
            ),
            "expected the wallpaper, then the popup with a backdrop; got {opened:?}"
        );
        assert_eq!(
            t.reads.try_iter().count(),
            1,
            "reading it back must be tried first"
        );

        assert_eq!(
            drawn_after(open.clone()),
            vec![],
            "nothing changed, so nothing must be drawn"
        );
        assert!(
            t.repaints
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "nothing changed, so nothing must be repainted"
        );

        drawn_after(vec![wallpaper]);
        assert_eq!(
            drawn_after(open),
            opened,
            "the wallpaper is the same picture, so its generation must be too"
        );
    }

    /// A panel already open over the wallpaper shows the same picture as the one
    /// drawn again for a popup, so it is left alone.
    #[test]
    fn a_wallpaper_drawn_again_for_a_popup_does_not_repaint_an_open_panel() {
        let mut readable = true;
        let mut t = test_outputs_reading(move |region| {
            std::mem::replace(&mut readable, false).then(|| read_painted(region))
        });
        let mut sets = SurfaceSets::new();
        let mut ctx = HashMap::new();
        let (mut panel, wallpaper) = panel_over_wallpaper("READ-ONCE");
        panel.content = root_bg_img();
        let mut popup = panel.clone();
        popup.id = "READ-ONCE-popup".into();
        popup.y = 40;

        sets.reconcile_all(vec![wallpaper.clone()], &mut ctx, &mut t.outputs, None);
        let _ = t.commands.try_iter().count();
        let _ = t.drawn.try_iter().count();

        let mut drawn_after = |specs: Vec<SurfaceSpec>| {
            sets.reconcile_all(specs, &mut ctx, &mut t.outputs, None);
            t.drawn.try_iter().collect::<Vec<Drawn>>()
        };

        let opened = drawn_after(vec![panel.clone(), wallpaper.clone()]);
        assert!(
            matches!(opened.as_slice(), [(id, Some(_))] if *id == panel.id),
            "precondition: the panel's slice is read back; got {opened:?}"
        );
        let all = vec![panel, popup.clone(), wallpaper.clone()];
        assert_eq!(
            drawn_after(all.clone()),
            vec![(wallpaper.id, None), (popup.id, opened[0].1)],
            "expected the wallpaper, then the popup over the panel's generation"
        );
        assert_eq!(drawn_after(all), vec![], "nothing changed since");
        assert!(
            t.repaints
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "the open panel shows the same wallpaper, so it must not be repainted"
        );
    }

    /// Only the part of a popup that lies on the wallpaper is read back. The rest
    /// of its backdrop is transparent.
    #[test]
    fn a_popup_partly_off_the_wallpaper_reads_only_the_part_on_it() {
        // Popups of 100x30 over a wallpaper of 100x100.
        let bottom_right = Rect {
            x: 60,
            y: 80,
            width: 40,
            height: 20,
        };
        let top_left = Rect {
            x: 0,
            y: 0,
            width: 70,
            height: 20,
        };
        for (output, x, y, region) in [
            ("OFF-BOTTOM-RIGHT", 60, 80, bottom_right),
            ("OFF-TOP-LEFT", -30, -10, top_left),
        ] {
            let mut t = test_outputs_reading(|region| Some(read_painted(region)));
            let mut sets = SurfaceSets::new();
            let mut ctx = HashMap::new();
            let (mut popup, wallpaper) = panel_over_wallpaper(output);
            popup.content = root_bg_img();
            (popup.x, popup.y) = (x, y);

            sets.reconcile_all(vec![wallpaper.clone()], &mut ctx, &mut t.outputs, None);
            let _ = t.commands.try_iter().count();
            sets.reconcile_all(vec![popup, wallpaper], &mut ctx, &mut t.outputs, None);

            assert_eq!(
                t.reads.try_iter().collect::<Vec<_>>(),
                vec![(output.to_string(), region)],
                "{output}: only the part on the wallpaper must be read"
            );
            let expected: Vec<u8> = (y..y + 30)
                .flat_map(|y| (x..x + 100).map(move |x| (x, y)))
                .flat_map(|(x, y)| {
                    if (0..100).contains(&x) && (0..100).contains(&y) {
                        let [r, g, b] = painted_rgb(x, y);
                        [r, g, b, 0xFF]
                    } else {
                        [0; 4]
                    }
                })
                .collect();
            let backdrop = t.backdrops.try_iter().next().expect("the popup has one");
            assert!(
                backdrop_pixels(&backdrop) == expected,
                "{output}: the backdrop must be transparent off the wallpaper"
            );
        }
    }

    /// A wallpaper that changes while the popup is closed is sampled as it is now.
    /// Both frames stay alive here, so only the record of the latest one keeps the
    /// popup off the old one.
    #[test]
    fn a_popup_reopened_after_the_wallpaper_changed_samples_the_new_wallpaper() {
        let (mut tx, rx, _repaints, drawn) = test_outputs_with_drawn();
        let mut sets = SurfaceSets::new();
        let mut ctx = HashMap::new();
        let (mut popup, wallpaper) = panel_over_wallpaper("CHANGED");
        popup.content = root_bg_img();
        let mut changed = wallpaper.clone();
        changed.content = serde_json::json!("changed");

        let mut drawn_after = |specs: Vec<SurfaceSpec>| {
            sets.reconcile_all(specs, &mut ctx, &mut tx, None);
            drawn.try_iter().collect::<Vec<Drawn>>()
        };

        drawn_after(vec![wallpaper.clone()]);
        let opened = drawn_after(vec![popup.clone(), wallpaper.clone()]);
        drawn_after(vec![wallpaper]);
        assert_eq!(
            drawn_after(vec![changed.clone()]),
            vec![(changed.id.clone(), None)],
            "precondition: the changed wallpaper is painted once"
        );
        let on_screen: Vec<_> = rx
            .try_iter()
            .filter(|c| matches!(c, SurfaceCommand::PaintWallpaper { .. }))
            .collect();
        assert_eq!(on_screen.len(), 2, "precondition: both frames are kept");

        let reopened = drawn_after(vec![popup.clone(), changed]);
        assert!(
            matches!(reopened.as_slice(), [(id, Some(_))] if *id == popup.id),
            "only the popup must be drawn, with a backdrop; got {reopened:?}"
        );
        assert_ne!(
            reopened, opened,
            "the wallpaper changed, so its generation must too"
        );
    }

    /// Issue #452: a window destroyed from outside leaves its key in the store,
    /// so the diff sees nothing to do and the panel never comes back.
    #[test]
    fn a_forgotten_panel_is_created_again_on_the_next_reconcile() {
        let (mut tx, rx, _repaints) = test_outputs();
        let mut sets = SurfaceSets::new();
        let panel = make_spec_data("p1");

        sets.reconcile_all(vec![panel.clone()], &mut HashMap::new(), &mut tx, None);
        let _ = rx.try_iter().count();

        sets.reconcile_all(vec![panel.clone()], &mut HashMap::new(), &mut tx, None);
        assert_eq!(rx.try_iter().count(), 0, "an unchanged panel stays quiet");

        sets.forget("p1");
        assert!(sets.spec("p1").is_none());
        sets.reconcile_all(vec![panel], &mut HashMap::new(), &mut tx, None);

        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, SurfaceCommand::Create { spec, .. } if spec.id == "p1")),
            "the panel must be created again; got {} commands",
            cmds.len()
        );
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, SurfaceCommand::Delete { .. })),
            "forgetting must not delete: the window is already gone"
        );
    }

    fn output_info(name: &str, x: i16, y: i16) -> crate::layout::OutputInfo {
        crate::layout::OutputInfo {
            name: name.to_string(),
            x,
            y,
            width: 1920,
            height: 1080,
            dpr: 1.0,
        }
    }

    /// The regression test for issue #537: an anchored panel's declared spec
    /// (`x`, `y`, `anchor`, `output` name) never encodes the
    /// Screen's own absolute position, so a RandR correction arriving after
    /// the panel already exists has to be visible through `ctx`, not `new`.
    #[test]
    fn panel_spec_reconcile_self_emits_move_when_resolved_output_rect_changes_but_spec_is_unchanged(
    ) {
        let (mut tx, rx, _repaints) = test_outputs();
        let mut next = make_spec_data("p1");
        next.output = Some("DP-2".into());
        let mut state = make_state_with_ctx(
            next.clone(),
            &HashMap::from([(
                "DP-2".to_string(),
                output_info("DP-2", 0, -10), // the bad startup reading
            )]),
        );

        // Same spec, but the Screen map now reports the corrected geometry —
        // e.g. a later, legitimate OutputsChanged event.
        let mut ctx = HashMap::from([("DP-2".to_string(), output_info("DP-2", 0, 0))]);
        <Surface as Lifecycle>::reconcile_self(Surface(next), &mut state, &mut ctx, &mut tx)
            .unwrap();

        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.iter()
                .any(|c| matches!(c, SurfaceCommand::Move(s) if s.id == "p1")),
            "reconcile_self must emit Move when the resolved Screen rect changes, \
             even though the declared spec is byte-identical; got {} commands",
            cmds.len()
        );
    }

    #[test]
    fn panel_spec_reconcile_self_emits_nothing_when_output_rect_is_also_unchanged() {
        let (mut tx, rx, _repaints) = test_outputs();
        let mut next = make_spec_data("p1");
        next.output = Some("DP-2".into());
        let rect = HashMap::from([("DP-2".to_string(), output_info("DP-2", 0, 0))]);
        let mut state = make_state_with_ctx(next.clone(), &rect);

        let mut ctx = rect;
        <Surface as Lifecycle>::reconcile_self(Surface(next), &mut state, &mut ctx, &mut tx)
            .unwrap();

        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            cmds.is_empty(),
            "an unchanged spec AND an unchanged resolved Screen rect must emit nothing; got {} commands",
            cmds.len()
        );
    }

    #[test]
    fn panel_spec_exit_emits_delete_with_id() {
        let (mut tx, rx, _repaints) = test_outputs();
        let state = make_state(make_spec_data("p1"));
        <Surface as Lifecycle>::exit(state, &mut HashMap::new(), &mut tx).unwrap();
        let cmds: Vec<SurfaceCommand> = rx.try_iter().collect();
        assert!(
            matches!(cmds.as_slice(), [SurfaceCommand::Delete { id }] if id == "p1"),
            "exit must emit exactly one Delete command carrying the id"
        );
    }
}
