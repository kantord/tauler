use std::collections::HashMap;
use std::sync::Arc;

use crate::display_manager::DisplayManager;
use crate::layout::{OutputInfo, SurfaceSpec};

/// A rasterized panel frame ready to be committed to a display.
///
/// Pixel data is `Arc<Vec<u8>>` so the pipeline, the command channel, and
/// the presenter's coalescing buffer share one allocation via ref-count.
/// X11's existing `Panel::bgrx` is already this type, so the pipeline can
/// clone the Arc directly with no byte copy.
#[derive(Clone, Debug)]
pub struct SurfaceFrame {
    pub pixels: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    /// The Trace of the input these pixels answer, if it is being traced.
    pub trace: Option<crate::trace::Trace>,
}

/// The typed vocabulary the pipeline speaks to the presenter.
///
/// Lifecycle variants (`Create`, `Move`, `Resize`, `Delete`) are applied
/// immediately by the presenter thread. `UpdatePicture` triggers a
/// `DM::update_image` call on the presenter thread as soon as it is drained
/// from the command channel. `Shutdown` is intercepted by `drain_commands`
/// before reaching `Presenter::apply` — it is never passed to `apply`.
#[derive(Debug)]
pub enum SurfaceCommand {
    Create {
        spec: SurfaceSpec,
        frame: SurfaceFrame,
    },
    Move(SurfaceSpec),
    Resize {
        spec: SurfaceSpec,
        frame: SurfaceFrame,
    },
    Delete {
        id: String,
    },
    UpdatePicture {
        id: String,
        frame: SurfaceFrame,
    },
    /// Paint a `<wallpaper>` into its Screen's slice of the desktop background.
    ///
    /// Wallpapers get their own command because their whole lifecycle is one
    /// verb. They own no window, so there is nothing to move, resize or destroy,
    /// and re-painting is the same operation as first painting. Riding the panel
    /// variants would mean a wallpaper branch inside `Create`, `Delete` and
    /// `UpdatePicture` to say "not that kind" three times over.
    PaintWallpaper {
        spec: SurfaceSpec,
        frame: SurfaceFrame,
    },
    /// Read part of the wallpaper on `output` back from the display.
    ///
    /// Commands are applied in order, so this sees the last wallpaper sent before
    /// it. The sender waits for the reply; a dropped one means `None`.
    ReadWallpaper {
        output: String,
        /// Physical pixels from the wallpaper's top left, clipped to the wallpaper.
        region: crate::layout::Rect,
        /// Tightly packed BGRX, `region.width * region.height * 4` bytes, or `None`
        /// if this backend cannot read it.
        reply: std::sync::mpsc::Sender<Option<Vec<u8>>>,
    },
    Shutdown,
}

/// The presenter's end of the event channel, paired with the loop's notifier.
///
/// The loop does not wait on this channel — it waits on the notifier — so an
/// event sent without a ping sits until something else wakes the loop. That is
/// what made a pointer event wait up to a whole supervision interval. Every send
/// pings, and the ping is `try_send` on a capacity-1 channel, so a flood of
/// motion events costs one wakeup and the pass it wakes drains all of them.
#[derive(Clone)]
pub struct PresenterEvents {
    tx: std::sync::mpsc::Sender<PresenterEvent>,
    notify: std::sync::mpsc::SyncSender<()>,
}

impl PresenterEvents {
    pub fn new(
        tx: std::sync::mpsc::Sender<PresenterEvent>,
        notify: std::sync::mpsc::SyncSender<()>,
    ) -> Self {
        PresenterEvents { tx, notify }
    }

    pub fn send(
        &self,
        event: PresenterEvent,
    ) -> Result<(), std::sync::mpsc::SendError<PresenterEvent>> {
        let sent = self.tx.send(event);
        let _ = self.notify.try_send(());
        sent
    }
}

/// The pipeline's end of the command channel, paired with whatever wakes the presenter.
///
/// The mirror of [`PresenterEvents`]: a presenter sleeps on its display's events, not
/// on this channel, so every send also wakes it (ADR 0042). How is up to the platform.
#[derive(Clone)]
pub struct CommandSender {
    tx: std::sync::mpsc::Sender<SurfaceCommand>,
    // After `tx`: fields drop in order, and the presenter must find the channel
    // already disconnected when the last sender's drop wakes it.
    wake: WakeOnDrop,
}

#[derive(Clone)]
struct WakeOnDrop(Arc<dyn Fn() + Send + Sync>);

impl Drop for WakeOnDrop {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl CommandSender {
    pub fn new(
        tx: std::sync::mpsc::Sender<SurfaceCommand>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        CommandSender {
            tx,
            wake: WakeOnDrop(Arc::new(wake)),
        }
    }

    // The error hands the unsent command back, as `mpsc::Sender::send` does.
    #[allow(clippy::result_large_err)]
    pub fn send(
        &self,
        command: SurfaceCommand,
    ) -> Result<(), std::sync::mpsc::SendError<SurfaceCommand>> {
        let sent = self.tx.send(command);
        (self.wake.0)();
        sent
    }
}

/// For a receiver that blocks on the channel itself and needs no waking.
impl From<std::sync::mpsc::Sender<SurfaceCommand>> for CommandSender {
    fn from(tx: std::sync::mpsc::Sender<SurfaceCommand>) -> Self {
        CommandSender::new(tx, || {})
    }
}

/// Where in a gesture a pointer event falls (`docs/adr/0020`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerPhase {
    /// A button went down. Fires `on_click` and `on_drag`, and starts a capture.
    Press,
    /// The pointer moved with a button held. Only a capture answers these.
    Move,
    /// The button came up. Ends the capture; dispatches nothing.
    Release,
}

/// A press, a motion or a release, with the surface it landed on.
///
/// One type rather than eight arguments: every stage from the presenter to the
/// capture state machine needs the same set, and they only ever travel together.
#[derive(Debug, Clone)]
pub struct PointerEvent {
    pub panel_id: String,
    /// Physical pixels, relative to the panel.
    pub x: f32,
    pub y: f32,
    pub phys_width: u32,
    pub phys_height: u32,
    pub dpr: f32,
    pub phase: PointerPhase,
    /// Which buttons are held, as a DOM `buttons` bitmask: 1 primary, 2 secondary,
    /// 4 auxiliary. Handed to handlers untouched.
    pub buttons: u16,
    /// The Trace begun when the display server delivered this event, if the
    /// journey is being traced (ADR 0042).
    pub trace: Option<crate::trace::Trace>,
}

/// Events the presenter thread sends back to the pipeline.
pub enum PresenterEvent {
    /// The pipeline should re-render all panels and flush.
    NeedsRender,
    /// The set of connected Screens (and their DPRs) has changed.
    OutputsChanged {
        outputs: Vec<OutputInfo>,
        /// The Screen to treat as primary, re-resolved fresh (never trusted
        /// from a prior run or an unordered iteration order — issue #525 bug #3).
        primary_name: String,
        /// The DPR an implicit-primary panel and `ctx.screen_width` should
        /// agree on — re-derived fresh, never the primary Screen's own
        /// RandR-mm density (issue #525 bug #6's other half: overwriting this
        /// with that value on every Screens-changed event is what let the bug recur
        /// after any hotplug even with a one-time panel-level fix).
        context_dpr: f32,
        /// The DPI `ctx.dpi` and a service's init event report. Carried beside
        /// `context_dpr`, not derived from it: on Wayland it is 96 whatever the scale.
        context_dpi: f32,
    },
    /// A pointer event, routed back for hit-testing in the pipeline.
    Pointer(PointerEvent),
    /// A panel's window was destroyed by something other than tauler (an
    /// `xkill`, the compositor, a server restart). The presenter has already
    /// dropped it; the pipeline must forget it too so the next reconcile
    /// creates it again (issue #452).
    SurfaceLost { id: String },
}

/// Owns the window state: one `DM::Panel` per live panel id. Does NOT own the
/// `DisplayManager` — callers pass `&mut DM` into `apply`.
///
/// Wallpapers are deliberately absent from `panels`: `PaintWallpaper` carries
/// everything the backend needs to paint. Backends may still keep per-wallpaper
/// state (Wayland keeps a layer surface), so `Delete` of an id that is not a
/// panel is forwarded to [`DisplayManager::delete_wallpaper`].
pub struct Presenter<DM: DisplayManager> {
    pub panels: HashMap<String, DM::Panel>,
    /// The physical size each panel's window currently has, as the last
    /// `Create` or `Resize` set it.
    ///
    /// Repaints are rasterized off the tick thread ([`crate::render::worker`]),
    /// so a frame can arrive for a size the window no longer has. `update_image`
    /// chunks the buffer by the window's width, so painting a mismatched frame
    /// garbles the panel. This is what a mismatch is measured against.
    sizes: HashMap<String, (u32, u32)>,
}

/// Bundles `dm: DM` and `presenter: Presenter<DM>` so they travel together
/// as one owned unit. Lives on a dedicated thread; the main `App` interacts
/// with it only through `SurfaceCommand` / `PresenterEvent` mpsc channels.
pub struct PresentationThread<DM: DisplayManager> {
    pub dm: DM,
    pub presenter: Presenter<DM>,
}

impl<DM: DisplayManager> PresentationThread<DM> {
    pub fn new(dm: DM) -> Self {
        Self {
            dm,
            presenter: Presenter::new(),
        }
    }
}

impl<DM: DisplayManager> Default for Presenter<DM> {
    fn default() -> Self {
        Self {
            panels: HashMap::new(),
            sizes: HashMap::new(),
        }
    }
}

impl<DM: DisplayManager> Presenter<DM> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop a panel whose window no longer exists, handing back its handle so
    /// the backend can release what it still holds. Unlike `Delete`, this never
    /// asks the display to destroy anything.
    pub fn lose(&mut self, id: &str) -> Option<DM::Panel> {
        self.sizes.remove(id);
        self.panels.remove(id)
    }

    /// Apply one command to the display. When an `UpdatePicture` frame carries a
    /// [`Trace`](crate::trace::Trace), its report is logged (target
    /// `tauler::trace`) the moment the frame is on screen (ADR 0042).
    pub fn apply(&mut self, cmd: SurfaceCommand, dm: &mut DM) -> anyhow::Result<()> {
        match cmd {
            SurfaceCommand::Create { spec, frame } => {
                let id = spec.id.clone();
                // Overwriting the entry would drop the only handle to a live
                // window. Reachable when a stale `SurfaceLost` makes the pipeline
                // re-create a panel that was already re-created.
                if let Some(old) = self.panels.remove(&id) {
                    dm.delete_window(old)?;
                }
                let panel = dm.create_window(&spec, &frame)?;
                self.sizes.insert(id.clone(), (frame.width, frame.height));
                self.panels.insert(id, panel);
            }
            SurfaceCommand::Move(spec) => {
                if let Some(panel) = self.panels.get_mut(&spec.id) {
                    dm.update_position(panel, &spec)?;
                }
            }
            SurfaceCommand::Resize { spec, frame } => {
                if let Some(panel) = self.panels.get_mut(&spec.id) {
                    dm.update_dimensions(panel, &spec)?;
                    self.sizes
                        .insert(spec.id.clone(), (frame.width, frame.height));
                    if let Err(e) = dm.update_image(panel, &frame.pixels) {
                        tracing::error!(panel = %spec.id, error = %e, "presenter resize update_image failed");
                    }
                }
            }
            SurfaceCommand::Delete { id } => {
                self.sizes.remove(&id);
                if let Some(panel) = self.panels.remove(&id) {
                    dm.delete_window(panel)?;
                } else {
                    // Not a panel, so it may be a wallpaper: those are not
                    // tracked here, the backend owns whatever it keeps.
                    dm.delete_wallpaper(&id);
                }
            }
            SurfaceCommand::UpdatePicture { id, frame } => {
                // A repaint rendered for a size the window no longer has is
                // stale by definition: the resize that changed the size
                // repainted synchronously with a newer frame, so what is on
                // screen is already ahead of this one.
                if self.sizes.get(&id) != Some(&(frame.width, frame.height)) {
                    tracing::debug!(
                        panel = %id,
                        frame = ?(frame.width, frame.height),
                        window = ?self.sizes.get(&id),
                        "dropping a repaint rendered for a stale size"
                    );
                    return Ok(());
                }
                if let Some(panel) = self.panels.get_mut(&id) {
                    if let Err(e) = dm.update_image(panel, &frame.pixels) {
                        tracing::error!(panel = %id, error = %e, "presenter update_image failed");
                    } else if let Some(t) = frame.trace.as_ref() {
                        tracing::debug!(
                            target: "tauler::trace",
                            panel = %id,
                            "{}",
                            t.report(std::time::Instant::now())
                        );
                    }
                }
            }
            SurfaceCommand::PaintWallpaper { spec, frame } => {
                dm.paint_wallpaper(&spec, &frame)?;
            }
            SurfaceCommand::ReadWallpaper {
                output,
                region,
                reply,
            } => {
                let _ = reply.send(dm.read_wallpaper(&output, region));
            }
            SurfaceCommand::Shutdown => {
                unreachable!("Shutdown is intercepted by drain_commands before apply is called")
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A presenter asleep on its display learns that every sender is gone only from
    /// the wake, so the channel must already be disconnected when it comes.
    #[test]
    fn dropping_the_last_sender_wakes_the_presenter_after_disconnecting() {
        use std::sync::mpsc::{channel, TryRecvError};
        let (tx, rx) = channel();
        let (seen_tx, seen_rx) = channel();
        let rx = std::sync::Mutex::new(rx);
        let sender = CommandSender::new(tx, move || {
            let _ = seen_tx.send(rx.lock().unwrap().try_recv().err());
        });

        drop(sender);

        assert_eq!(seen_rx.try_recv(), Ok(Some(TryRecvError::Disconnected)));
    }

    struct MockDM {
        calls: Vec<String>,
        next_id: u32,
        wallpaper_supported: bool,
    }

    impl MockDM {
        fn new() -> Self {
            MockDM {
                calls: Vec::new(),
                next_id: 0,
                wallpaper_supported: true,
            }
        }
    }

    impl DisplayManager for MockDM {
        type Panel = u32;
        fn create_window(
            &mut self,
            spec: &SurfaceSpec,
            _frame: &SurfaceFrame,
        ) -> anyhow::Result<u32> {
            self.next_id += 1;
            self.calls
                .push(format!("create:{}:{}", spec.id, self.next_id));
            Ok(self.next_id)
        }
        fn update_position(&mut self, panel: &mut u32, spec: &SurfaceSpec) -> anyhow::Result<()> {
            self.calls.push(format!("move:{}:{}", spec.id, panel));
            Ok(())
        }
        fn update_dimensions(&mut self, panel: &mut u32, spec: &SurfaceSpec) -> anyhow::Result<()> {
            self.calls.push(format!("resize:{}:{}", spec.id, panel));
            Ok(())
        }
        fn update_image(&mut self, panel: &mut u32, _bgrx: &Arc<Vec<u8>>) -> anyhow::Result<()> {
            self.calls.push(format!("image:{}", panel));
            Ok(())
        }
        fn delete_window(&mut self, panel: u32) -> anyhow::Result<()> {
            self.calls.push(format!("delete:{}", panel));
            Ok(())
        }
        fn paint_wallpaper(
            &mut self,
            spec: &SurfaceSpec,
            _frame: &SurfaceFrame,
        ) -> anyhow::Result<()> {
            if !self.wallpaper_supported {
                anyhow::bail!("wallpaper unsupported");
            }
            self.calls.push(format!("paint_wallpaper:{}", spec.id));
            Ok(())
        }
        fn delete_wallpaper(&mut self, id: &str) {
            self.calls.push(format!("delete_wallpaper:{id}"));
        }
    }

    fn spec(id: &str) -> SurfaceSpec {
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

    fn blank_frame() -> SurfaceFrame {
        SurfaceFrame {
            pixels: Arc::new(vec![0u8; 4]),
            width: 1,
            height: 1,
            trace: None,
        }
    }

    fn sized_frame(width: u32, height: u32) -> SurfaceFrame {
        SurfaceFrame {
            pixels: Arc::new(vec![0u8; (width * height * 4) as usize]),
            width,
            height,
            trace: None,
        }
    }

    fn wallpaper_spec(id: &str) -> SurfaceSpec {
        SurfaceSpec {
            kind: crate::layout::SurfaceKind::Wallpaper,
            ..spec(id)
        }
    }

    #[test]
    fn presenter_paint_wallpaper_calls_the_backend_and_tracks_nothing() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::PaintWallpaper {
                spec: wallpaper_spec("bg"),
                frame: blank_frame(),
            },
            &mut dm,
        )
        .unwrap();
        assert!(
            !p.panels.contains_key("bg"),
            "a wallpaper owns no window, so it must not be tracked as a panel"
        );
        assert!(
            dm.calls.iter().any(|c| c == "paint_wallpaper:bg"),
            "dm.calls: {:?}",
            dm.calls
        );
    }

    /// Repainting is the same operation as first painting — there is no
    /// create/update distinction to get wrong.
    #[test]
    fn presenter_repeated_paint_wallpaper_just_repaints() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        for _ in 0..2 {
            p.apply(
                SurfaceCommand::PaintWallpaper {
                    spec: wallpaper_spec("bg"),
                    frame: blank_frame(),
                },
                &mut dm,
            )
            .unwrap();
        }
        assert_eq!(
            dm.calls
                .iter()
                .filter(|c| *c == "paint_wallpaper:bg")
                .count(),
            2,
            "each PaintWallpaper must reach the backend; got {:?}",
            dm.calls
        );
    }

    /// A wallpaper owns no panel, but a backend may still hold a surface for it
    /// (Wayland); deleting the node must tell the backend to drop it.
    #[test]
    fn presenter_delete_of_a_wallpaper_tells_the_backend_to_drop_it() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::PaintWallpaper {
                spec: wallpaper_spec("bg"),
                frame: blank_frame(),
            },
            &mut dm,
        )
        .unwrap();
        p.apply(SurfaceCommand::Delete { id: "bg".into() }, &mut dm)
            .unwrap();
        assert!(
            dm.calls.iter().any(|c| c == "delete_wallpaper:bg"),
            "dm.calls: {:?}",
            dm.calls
        );
    }

    /// A backend with no wallpaper support (Wayland, macOS) surfaces the failure
    /// rather than silently dropping the node.
    #[test]
    fn presenter_surfaces_the_error_when_backend_rejects_a_wallpaper() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        dm.wallpaper_supported = false;
        let result = p.apply(
            SurfaceCommand::PaintWallpaper {
                spec: wallpaper_spec("bg"),
                frame: blank_frame(),
            },
            &mut dm,
        );
        assert!(result.is_err(), "the backend's error must propagate");
    }

    #[test]
    fn presenter_create_calls_dm_create_window_and_tracks_panel() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::Create {
                spec: spec("p1"),
                frame: blank_frame(),
            },
            &mut dm,
        )
        .unwrap();
        assert!(
            p.panels.contains_key("p1"),
            "panel id must be tracked after Create"
        );
        assert!(
            dm.calls.iter().any(|c| c.starts_with("create:p1")),
            "dm.calls: {:?}",
            dm.calls
        );
    }

    /// A second `Create` for a live id — a stale `SurfaceLost` makes the
    /// pipeline ask for one — must not strand the first window with no handle.
    #[test]
    fn presenter_create_for_a_live_id_destroys_the_old_window_first() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        for _ in 0..2 {
            p.apply(
                SurfaceCommand::Create {
                    spec: spec("p1"),
                    frame: blank_frame(),
                },
                &mut dm,
            )
            .unwrap();
        }
        assert_eq!(
            dm.calls,
            ["create:p1:1", "delete:1", "create:p1:2"],
            "the first window must be deleted, not orphaned"
        );
    }

    #[test]
    fn presenter_delete_removes_panel_and_calls_dm_delete_window() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::Create {
                spec: spec("p1"),
                frame: blank_frame(),
            },
            &mut dm,
        )
        .unwrap();
        p.apply(
            SurfaceCommand::Delete {
                id: "p1".to_string(),
            },
            &mut dm,
        )
        .unwrap();
        assert!(
            !p.panels.contains_key("p1"),
            "panel id must be removed after Delete"
        );
        assert!(
            dm.calls.iter().any(|c| c.starts_with("delete:")),
            "dm.calls: {:?}",
            dm.calls
        );
    }

    #[test]
    fn presenter_update_picture_calls_update_image_immediately() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::Create {
                spec: spec("p1"),
                frame: blank_frame(),
            },
            &mut dm,
        )
        .unwrap();
        let frame = SurfaceFrame {
            pixels: Arc::new(vec![42u8; 4]),
            width: 1,
            height: 1,
            trace: None,
        };
        p.apply(
            SurfaceCommand::UpdatePicture {
                id: "p1".to_string(),
                frame,
            },
            &mut dm,
        )
        .unwrap();
        assert!(
            dm.calls.iter().any(|c| c.starts_with("image:")),
            "UpdatePicture must call dm.update_image immediately; got {:?}",
            dm.calls
        );
    }

    /// Repaints are rasterized off the tick thread, so a frame can arrive after
    /// the panel it was rendered for has been resized. `update_image` chunks the
    /// buffer by the *window's* width, so painting it would garble the panel.
    /// Dropping it loses nothing: every resize repaints synchronously with a
    /// correctly-sized frame, so the dropped frame is older than what is already
    /// on screen.
    #[test]
    fn presenter_drops_a_frame_that_does_not_match_the_panels_current_size() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::Create {
                spec: spec("p1"),
                frame: sized_frame(100, 30),
            },
            &mut dm,
        )
        .unwrap();
        p.apply(
            SurfaceCommand::Resize {
                spec: spec("p1"),
                frame: sized_frame(200, 60),
            },
            &mut dm,
        )
        .unwrap();
        let images_before = dm.calls.iter().filter(|c| c.starts_with("image:")).count();
        p.apply(
            SurfaceCommand::UpdatePicture {
                id: "p1".to_string(),
                frame: sized_frame(100, 30),
            },
            &mut dm,
        )
        .unwrap();
        assert_eq!(
            dm.calls.iter().filter(|c| c.starts_with("image:")).count(),
            images_before,
            "a frame rendered for the pre-resize size must not reach the backend; got {:?}",
            dm.calls
        );
    }

    /// The guard must not swallow the frames it exists alongside: one matching
    /// the current size still paints.
    #[test]
    fn presenter_applies_a_frame_that_matches_the_panels_current_size() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::Create {
                spec: spec("p1"),
                frame: sized_frame(100, 30),
            },
            &mut dm,
        )
        .unwrap();
        p.apply(
            SurfaceCommand::Resize {
                spec: spec("p1"),
                frame: sized_frame(200, 60),
            },
            &mut dm,
        )
        .unwrap();
        let images_before = dm.calls.iter().filter(|c| c.starts_with("image:")).count();
        p.apply(
            SurfaceCommand::UpdatePicture {
                id: "p1".to_string(),
                frame: sized_frame(200, 60),
            },
            &mut dm,
        )
        .unwrap();
        assert_eq!(
            dm.calls.iter().filter(|c| c.starts_with("image:")).count(),
            images_before + 1,
            "a frame matching the post-resize size must paint; got {:?}",
            dm.calls
        );
    }

    #[test]
    fn presenter_update_picture_for_unknown_panel_is_noop() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        let frame = SurfaceFrame {
            pixels: Arc::new(vec![42u8; 4]),
            width: 1,
            height: 1,
            trace: None,
        };
        p.apply(
            SurfaceCommand::UpdatePicture {
                id: "ghost".to_string(),
                frame,
            },
            &mut dm,
        )
        .unwrap();
        assert!(
            !dm.calls.iter().any(|c| c.starts_with("image:")),
            "UpdatePicture for unknown panel must not call update_image; got {:?}",
            dm.calls
        );
    }

    #[test]
    fn presenter_move_and_resize_only_affect_matching_id() {
        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::Create {
                spec: spec("p1"),
                frame: blank_frame(),
            },
            &mut dm,
        )
        .unwrap();
        p.apply(SurfaceCommand::Move(spec("p2")), &mut dm).unwrap(); // unknown id: no-op
        p.apply(
            SurfaceCommand::Resize {
                spec: spec("p1"),
                frame: blank_frame(),
            },
            &mut dm,
        )
        .unwrap();
        assert!(
            dm.calls.iter().any(|c| c.starts_with("resize:p1")),
            "Resize on known id must call dm"
        );
        assert!(
            !dm.calls.iter().any(|c| c.starts_with("move:")),
            "Move on unknown id must be a no-op"
        );
    }

    /// ADR 0042: a frame that carries a Trace reports its journey exactly once,
    /// at the moment it reaches the screen; a frame without one says nothing.
    #[test]
    #[tracing_test::traced_test]
    fn a_traced_frame_reaching_the_screen_reports_its_journey() {
        use crate::trace::Trace;
        use std::time::Instant;

        let mut p: Presenter<MockDM> = Presenter::new();
        let mut dm = MockDM::new();
        p.apply(
            SurfaceCommand::Create {
                spec: spec("p1"),
                frame: sized_frame(4, 2),
            },
            &mut dm,
        )
        .unwrap();

        let traced = SurfaceFrame {
            trace: Some({
                let mut t = Trace::started_at(Instant::now());
                t.mark("queued", Instant::now());
                t
            }),
            ..sized_frame(4, 2)
        };
        p.apply(
            SurfaceCommand::UpdatePicture {
                id: "p1".to_string(),
                frame: traced,
            },
            &mut dm,
        )
        .unwrap();
        p.apply(
            SurfaceCommand::UpdatePicture {
                id: "p1".to_string(),
                frame: sized_frame(4, 2),
            },
            &mut dm,
        )
        .unwrap();

        logs_assert(|lines: &[&str]| {
            let n = lines.iter().filter(|l| l.contains("superseded=0")).count();
            match n {
                1 => Ok(()),
                _ => Err(format!(
                    "one traced frame, one report; an untraced frame reports nothing (got {n} reports)"
                )),
            }
        });
        assert!(
            logs_contain("presented="),
            "the report carries the presented hop"
        );
        assert!(logs_contain("total="), "the report carries the total");
    }
}
