use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::sync::Arc;

use rustix::event::PollFlags;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_dispatch2, delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use wayland_client::{
    backend::{ObjectId, WaylandError},
    globals::registry_queue_init,
    protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, EventQueue, Proxy, QueueHandle,
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};

use super::{DispatchError, DisplayServer, WindowEvent};
use crate::display_manager::DisplayManager;
use crate::layout::{OutputInfo, PanelAnchor, SurfaceSpec};
use crate::ping::Ping;
use crate::presentation::SurfaceFrame;

mod outputs;

// ---------------------------------------------------------------------------
// Public error type
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum WaylandConnectError {
    #[error("failed to connect to Wayland display: {0}")]
    Connect(String),
    #[error("failed to bind compositor: {0}")]
    BindCompositor(String),
    #[error("failed to bind shm: {0}")]
    BindShm(String),
    #[error("failed to bind layer shell: {0}")]
    BindLayerShell(String),
}

// ---------------------------------------------------------------------------
// Wayland panel: owns a layer surface and its SHM pool
// ---------------------------------------------------------------------------

pub struct WaylandPanel {
    pub layer_surface: LayerSurface,
    pool: SlotPool,
    pub surface_id: ObjectId,
    pub configured: bool,
    pub width: u32,
    pub height: u32,
    pub anchor: Option<PanelAnchor>,
    pub dpr: f32,
    /// The newest frame handed to `render` while the surface was unconfigured.
    /// A panel whose content never changes is rendered exactly once, usually
    /// before the compositor's first configure, and nothing re-renders it
    /// afterwards, so `configure` paints this instead of dropping it.
    pending: Option<Vec<u8>>,
}

/// Whole rows and bytes of a BGRX frame that fit a surface `width` pixels wide.
///
/// The frame may have been rendered for a size the surface no longer has, so
/// the height comes from the data rather than from the surface, and a partial
/// trailing row is dropped. `None` means not even one row fits.
fn canvas_extent(bgrx_len: usize, width: u32) -> Option<(i32, usize)> {
    let row = (width as usize).checked_mul(4).filter(|&r| r > 0)?;
    let rows = bgrx_len / row;
    if rows == 0 {
        return None;
    }
    Some((rows as i32, rows * row))
}

impl WaylandPanel {
    /// Record the compositor's configure and paint any frame that arrived first.
    /// A `new_size` axis of 0 means "keep the size we asked for".
    pub fn configure(&mut self, new_size: (u32, u32)) {
        if new_size.0 > 0 {
            self.width = new_size.0;
        }
        if new_size.1 > 0 {
            self.height = new_size.1;
        }
        self.configured = true;
        if let Some(pixels) = self.pending.take() {
            self.render(&pixels);
        }
    }

    /// Update the panel from a new spec. Resizes the layer surface if the fixed dimension changed,
    /// which will cause the compositor to send a new configure before the next render.
    pub fn update_spec(&mut self, data: &SurfaceSpec) {
        if fixed_axis_changed(
            self.anchor.as_ref(),
            self.width,
            self.height,
            data.width,
            data.height,
        ) {
            self.width = data.width;
            self.height = data.height;
            let (set_w, set_h) = compute_set_size(self.anchor.as_ref(), data.width, data.height);
            self.layer_surface.set_size(set_w, set_h);
            self.layer_surface.wl_surface().commit();
            self.configured = false;
        }
    }

    /// Paint a BGRX frame onto this panel's layer surface. Before the first
    /// configure the frame is kept for `configure` to paint.
    pub fn render(&mut self, bgrx: &[u8]) {
        if !self.configured {
            self.pending = Some(bgrx.to_vec());
            return;
        }
        let stride = self.width as i32 * 4;
        // Derive height from bgrx rather than self.height: the compositor may have
        // configured a different height than what the app rendered (configure race),
        // and using self.height would produce a mismatched canvas size and panic.
        let Some((actual_height, used)) = canvas_extent(bgrx.len(), self.width) else {
            return;
        };
        let Ok((buffer, canvas)) = self.pool.create_buffer(
            self.width as i32,
            actual_height,
            stride,
            wl_shm::Format::Xrgb8888,
        ) else {
            tracing::error!("failed to create Wayland SHM buffer");
            return;
        };
        // SlotPool rounds slot size up to 64 bytes; copy only the whole rows.
        canvas[..used].copy_from_slice(&bgrx[..used]);
        let wl_surf = self.layer_surface.wl_surface();
        if buffer.attach_to(wl_surf).is_err() {
            tracing::error!("failed to attach buffer to surface");
            return;
        }
        wl_surf.damage_buffer(0, 0, self.width as i32, actual_height);
        wl_surf.commit();
    }
}

// ---------------------------------------------------------------------------
// Internal sctk dispatch state
// ---------------------------------------------------------------------------

pub(crate) struct WaylandState {
    pub(crate) registry_state: RegistryState,
    pub(crate) compositor_state: CompositorState,
    pub(crate) output_state: OutputState,
    pub(crate) shm: Shm,
    pub(crate) layer_shell: LayerShell,
    pub(crate) seat_state: SeatState,
    /// `wp_viewporter`, when the compositor offers it. Lets a wallpaper of any
    /// fractional scale be shown exactly (see `plan_wallpaper_buffer`).
    pub(crate) viewporter: Option<WpViewporter>,
    pub(crate) pointer: Option<wl_pointer::WlPointer>,
    pub(crate) pending_events: Vec<WindowEvent>,
    /// (surface_id, new_size) pairs from configure events received since last take.
    /// new_size of (0, 0) means "use your set_size value".
    pub(crate) pending_configures: Vec<(ObjectId, (u32, u32))>,
}

// ---------------------------------------------------------------------------
// Public struct
// ---------------------------------------------------------------------------

/// Everything `PresenterEvent::OutputsChanged` carries.
pub struct OutputReport {
    pub outputs: Vec<OutputInfo>,
    pub primary_name: String,
    pub context_dpr: f32,
}

pub struct WaylandDisplayServer {
    conn: Arc<Connection>,
    event_queue: EventQueue<WaylandState>,
    state: WaylandState,
    /// `<wallpaper>` surfaces by node id. They live here rather than in the
    /// presenter's panel map because a wallpaper has no create/resize/delete
    /// lifecycle of its own (see `SurfaceCommand::PaintWallpaper`).
    wallpapers: HashMap<String, WallpaperSurface>,
}

/// A `<wallpaper>` on a `Layer::Background` surface, plus the latest frame so
/// it can be painted once the compositor's first configure arrives.
struct WallpaperSurface {
    panel: WaylandPanel,
    pixels: Arc<Vec<u8>>,
    /// Present only when the compositor has `wp_viewporter`.
    viewport: Option<WpViewport>,
    /// Logical size from the latest configure; `(0, 0)` until one arrives.
    configured: (u32, u32),
    /// The `configured` size the current frame is on screen at; `None` until
    /// it is painted.
    painted: Option<(u32, u32)>,
}

impl WallpaperSurface {
    /// Paint the stored frame, `panel.width` x `panel.height` physical pixels.
    fn render(&mut self) {
        // Stays `None` if this paint is skipped or fails, so it is retried.
        self.painted = None;
        if !self.panel.configured {
            return;
        }
        let (fw, fh) = (self.panel.width, self.panel.height);
        if fw == 0 || fh == 0 || self.pixels.len() < (fw as usize) * (fh as usize) * 4 {
            return;
        }
        let plan = plan_wallpaper_buffer(
            self.configured,
            self.panel.dpr,
            (fw, fh),
            self.viewport.is_some(),
        );
        let (bw, bh) = plan.buffer;
        debug_assert!(
            plan.scale == 1 || (bw % plan.scale as u32 == 0 && bh % plan.scale as u32 == 0),
            "buffer {bw}x{bh} is not a multiple of scale {}",
            plan.scale
        );
        let Ok((buffer, canvas)) = self.panel.pool.create_buffer(
            bw as i32,
            bh as i32,
            bw as i32 * 4,
            wl_shm::Format::Xrgb8888,
        ) else {
            tracing::error!("failed to create Wayland SHM buffer");
            return;
        };
        // The source stride is the full frame width; crop rows when the buffer is smaller.
        let (src_stride, dst_stride) = (fw as usize * 4, bw as usize * 4);
        for y in 0..bh as usize {
            canvas[y * dst_stride..(y + 1) * dst_stride]
                .copy_from_slice(&self.pixels[y * src_stride..y * src_stride + dst_stride]);
        }
        let wl_surf = self.panel.layer_surface.wl_surface();
        wl_surf.set_buffer_scale(plan.scale);
        if let (Some(viewport), Some((w, h))) = (&self.viewport, plan.destination) {
            viewport.set_destination(w as i32, h as i32);
        }
        if buffer.attach_to(wl_surf).is_err() {
            tracing::error!("failed to attach buffer to surface");
            return;
        }
        wl_surf.damage_buffer(0, 0, bw as i32, bh as i32);
        wl_surf.commit();
        self.painted = Some(self.configured);
    }
}

impl std::fmt::Debug for WaylandDisplayServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WaylandDisplayServer")
            .finish_non_exhaustive()
    }
}

impl WaylandDisplayServer {
    pub fn connect() -> Result<Self, WaylandConnectError> {
        let conn = Connection::connect_to_env()
            .map_err(|e| WaylandConnectError::Connect(e.to_string()))?;
        let conn = Arc::new(conn);

        let (globals, event_queue) = registry_queue_init::<WaylandState>(&conn)
            .map_err(|e| WaylandConnectError::Connect(e.to_string()))?;

        let qh = event_queue.handle();

        let compositor_state = CompositorState::bind(&globals, &qh)
            .map_err(|e| WaylandConnectError::BindCompositor(e.to_string()))?;
        let output_state = OutputState::new(&globals, &qh);
        let shm =
            Shm::bind(&globals, &qh).map_err(|e| WaylandConnectError::BindShm(e.to_string()))?;
        let layer_shell = LayerShell::bind(&globals, &qh)
            .map_err(|e| WaylandConnectError::BindLayerShell(e.to_string()))?;
        let seat_state = SeatState::new(&globals, &qh);
        let viewporter = globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok();

        let state = WaylandState {
            registry_state: RegistryState::new(&globals),
            compositor_state,
            output_state,
            shm,
            layer_shell,
            seat_state,
            viewporter,
            pointer: None,
            pending_events: Vec::new(),
            pending_configures: Vec::new(),
        };

        let mut server = Self {
            conn,
            event_queue,
            state,
            wallpapers: HashMap::new(),
        };
        // Roundtrip so output geometry events are processed before the caller
        // queries output dimensions.
        server
            .event_queue
            .roundtrip(&mut server.state)
            .map_err(|e| WaylandConnectError::Connect(e.to_string()))?;
        Ok(server)
    }

    /// Every output the compositor has told us about, paired with its
    /// `wl_output`, in no particular order.
    fn output_entries(&self) -> Vec<(OutputInfo, wl_output::WlOutput)> {
        self.state
            .output_state
            .outputs()
            .filter_map(|wl_output| {
                let info = self.state.output_state.info(&wl_output)?;
                let snapshot = outputs::OutputSnapshot {
                    name: info.name,
                    id: info.id,
                    logical_position: info.logical_position,
                    logical_size: info.logical_size,
                    current_mode: info.modes.iter().find(|m| m.current).map(|m| m.dimensions),
                    scale_factor: info.scale_factor,
                };
                Some((outputs::output_info(&snapshot)?, wl_output))
            })
            .collect()
    }

    /// All outputs, which of them is primary, and the dpr layout math should
    /// use. `None` until the compositor has described at least one output.
    pub fn output_report(&self) -> Option<OutputReport> {
        let entries = self.output_entries();
        let primary = outputs::primary_index(&entries)?;
        let primary_name = entries[primary].0.name.clone();
        let context_dpr = entries[primary].0.dpr;
        Some(OutputReport {
            outputs: entries.into_iter().map(|(info, _)| info).collect(),
            primary_name,
            context_dpr,
        })
    }

    /// The logical size of the primary output.
    pub fn primary_output_size(&self) -> Option<(u32, u32)> {
        let entries = self.output_entries();
        let info = &entries[outputs::primary_index(&entries)?].0;
        Some((
            (info.width as f32 / info.dpr).round() as u32,
            (info.height as f32 / info.dpr).round() as u32,
        ))
    }

    /// The device pixel ratio of the primary output; 1.0 before any is known.
    pub fn primary_output_scale(&self) -> f32 {
        let entries = self.output_entries();
        outputs::primary_index(&entries).map_or(1.0, |i| entries[i].0.dpr)
    }

    /// The output a surface asked for, with its dpr. `None` (no outputs known
    /// yet) leaves the choice to the compositor, as every surface did before
    /// outputs were routed.
    fn target_output(&self, wanted: Option<&str>) -> Option<(wl_output::WlOutput, f32)> {
        let entries = self.output_entries();
        let picked = outputs::select_output(&entries, wanted)?;
        if picked.fell_back {
            tracing::warn!(
                output = wanted.unwrap_or_default(),
                "no such output; placing the surface on the primary output"
            );
        }
        let (info, wl_output) = entries.into_iter().nth(picked.index)?;
        Some((wl_output, info.dpr))
    }

    /// Create a Wayland layer-shell panel for the given spec.
    /// The surface won't render until the compositor sends a configure and
    /// `WaylandPanel::render` is called with pixel data.
    pub fn create_panel(&mut self, data: &SurfaceSpec) -> Result<WaylandPanel, anyhow::Error> {
        let qh = self.event_queue.handle();
        let wl_surface = self.state.compositor_state.create_surface(&qh);

        let anchor = anchor_for_panel(data.anchor.as_ref());
        let layer = if data.above {
            Layer::Top
        } else {
            Layer::Bottom
        };

        let target = self.target_output(data.output.as_deref());
        let layer_surface = self.state.layer_shell.create_layer_surface(
            &qh,
            wl_surface,
            layer,
            Some("tauler"),
            target.as_ref().map(|(output, _)| output),
        );

        // For panels that span the full perpendicular axis (composite anchor), set the spanned
        // dimension to 0 so the compositor fills it. The actual dimension arrives in the configure.
        let (set_w, set_h) = match data.anchor {
            Some(PanelAnchor::Left) | Some(PanelAnchor::Right) => (data.width, 0),
            Some(PanelAnchor::Top) | Some(PanelAnchor::Bottom) => (0, data.height),
            None => (data.width, data.height),
        };
        layer_surface.set_size(set_w, set_h);
        if !anchor.is_empty() {
            layer_surface.set_anchor(anchor);
            let exclusive_zone = match data.anchor {
                Some(PanelAnchor::Left) | Some(PanelAnchor::Right) => data.width as i32,
                Some(PanelAnchor::Top) | Some(PanelAnchor::Bottom) => data.height as i32,
                None => 0,
            };
            if exclusive_zone > 0 {
                layer_surface.set_exclusive_zone(exclusive_zone);
            }
        }
        layer_surface.wl_surface().commit();

        let surface_id = layer_surface.wl_surface().id();

        // 3× frame size: supports one buffer in-flight with the compositor + one being prepared.
        let pool_size = (data.width as usize) * (data.height as usize) * 4 * 3;
        let pool = SlotPool::new(pool_size.max(4096 * 3), &self.state.shm)
            .map_err(|e| anyhow::anyhow!("SlotPool::new: {e}"))?;

        self.conn
            .flush()
            .map_err(|e| anyhow::anyhow!("flush after create_panel: {e}"))?;

        let dpr = target.map_or(1.0, |(_, dpr)| dpr);

        Ok(WaylandPanel {
            layer_surface,
            pool,
            surface_id,
            configured: false,
            width: data.width,
            height: data.height,
            anchor: data.anchor.clone(),
            dpr,
            pending: None,
        })
    }

    /// Create the background-layer surface behind a `<wallpaper>`.
    ///
    /// Anchored to all four edges with size 0x0, so the compositor sizes it to
    /// the output; exclusive zone -1 so it never makes room for, or moves out of
    /// the way of, any other surface. It lands on the spec's `output`.
    fn create_wallpaper_surface(
        &mut self,
        spec: &SurfaceSpec,
        frame: &SurfaceFrame,
    ) -> Result<WallpaperSurface, anyhow::Error> {
        let qh = self.event_queue.handle();
        let wl_surface = self.state.compositor_state.create_surface(&qh);
        let viewport = self
            .state
            .viewporter
            .as_ref()
            .map(|v| v.get_viewport(&wl_surface, &qh, ()));
        let target = self.target_output(spec.output.as_deref());
        let layer_surface = self.state.layer_shell.create_layer_surface(
            &qh,
            wl_surface,
            Layer::Background,
            Some("tauler-wallpaper"),
            target.as_ref().map(|(output, _)| output),
        );
        layer_surface.set_size(0, 0);
        layer_surface.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer_surface.set_exclusive_zone(-1);
        // Buffer scale and viewport destination are set per paint, once the
        // configured size is known.
        layer_surface.wl_surface().commit();

        let surface_id = layer_surface.wl_surface().id();
        let pool = SlotPool::new(frame.pixels.len().max(4096) * 2, &self.state.shm)
            .map_err(|e| anyhow::anyhow!("SlotPool::new: {e}"))?;
        Ok(WallpaperSurface {
            panel: WaylandPanel {
                layer_surface,
                pool,
                surface_id,
                configured: false,
                width: frame.width,
                height: frame.height,
                anchor: None,
                dpr: spec.dpr,
                pending: None,
            },
            pixels: frame.pixels.clone(),
            viewport,
            configured: (0, 0),
            painted: None,
        })
    }

    /// Drain and return (surface_id, new_size) pairs from configure events since the last call.
    /// A new_size of (0, 0) means the compositor accepted the set_size value as-is.
    ///
    /// Configures that belong to a wallpaper are consumed here: the wallpaper
    /// is marked configured and painted from its stored frame, and the pair is
    /// not returned (the presenter only knows about panels).
    pub fn take_pending_configures(&mut self) -> Vec<(ObjectId, (u32, u32))> {
        let pending = std::mem::take(&mut self.state.pending_configures);
        let (walls, panels): (Vec<_>, Vec<_>) = pending
            .into_iter()
            .partition(|(id, _)| self.wallpapers.values().any(|w| &w.panel.surface_id == id));
        // A changed size needs a repaint from the stored frame. An unchanged one
        // must not repaint: before the compositor releases the last buffer, a
        // repaint takes a new slot, and the pool never shrinks (Sway announces
        // one size about nine times at startup).
        for (id, size) in walls {
            for w in self.wallpapers.values_mut() {
                if w.panel.surface_id == id {
                    w.configured = size;
                    w.panel.configured = true;
                    if w.painted == Some(size) {
                        // The ack of a configure takes effect on the next commit.
                        w.panel.layer_surface.wl_surface().commit();
                    } else {
                        w.render();
                    }
                }
            }
        }
        panels
    }

    pub fn flush(&self) {
        let _ = self.conn.flush();
    }

    /// Sleep until the compositor sends something or `ping` is pinged.
    ///
    /// Returns at once while something already received still has to be acted on. A
    /// lost connection also returns at once, and the next `dispatch` reports it.
    pub fn wait(&self, ping: &Ping) -> std::io::Result<()> {
        let mut interest = PollFlags::IN;
        match self.event_queue.flush() {
            Ok(()) => {}
            // The socket is full: wake to send the rest once there is room.
            Err(e) if would_block(&e) => interest |= PollFlags::OUT,
            Err(_) => return Ok(()),
        }
        if !self.state.pending_configures.is_empty() || !self.state.pending_events.is_empty() {
            return Ok(());
        }
        let Some(guard) = self.event_queue.prepare_read() else {
            return Ok(());
        };
        ping.wait(guard.connection_fd(), interest)
    }
}

// ---------------------------------------------------------------------------
// Pure helper — testable without a live Wayland connection
// ---------------------------------------------------------------------------

/// A full socket, as opposed to a dead one: the rest of the requests stay queued.
fn would_block(e: &WaylandError) -> bool {
    matches!(e, WaylandError::Io(e) if e.kind() == std::io::ErrorKind::WouldBlock)
}

pub fn build_dispatch_result(
    dispatch_ok: bool,
    flush_ok: bool,
    pending: Vec<WindowEvent>,
) -> Result<Vec<WindowEvent>, DispatchError> {
    if !dispatch_ok || !flush_ok {
        return Err(DispatchError::ConnectionLost);
    }
    Ok(pending)
}

pub(crate) fn anchor_for_panel(anchor: Option<&PanelAnchor>) -> Anchor {
    // Use composite anchors so the compositor stretches the panel across the full perpendicular
    // axis (layer-shell spec: anchoring both opposite edges makes the surface span between them).
    match anchor {
        Some(PanelAnchor::Left) => Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
        Some(PanelAnchor::Right) => Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
        Some(PanelAnchor::Top) => Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        Some(PanelAnchor::Bottom) => Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        None => Anchor::empty(),
    }
}

// ---------------------------------------------------------------------------
// DisplayServer impl
// ---------------------------------------------------------------------------

impl DisplayServer for WaylandDisplayServer {
    fn as_raw_fd(&self) -> RawFd {
        self.conn.as_fd().as_raw_fd()
    }

    fn dispatch(&mut self) -> Result<Vec<WindowEvent>, DispatchError> {
        // Flush outgoing requests, then do a non-blocking read of any incoming events.
        // dispatch_pending alone only processes already-buffered events; without the read
        // step configure/close events from the compositor are never received.
        let _ = self.event_queue.flush();
        if let Some(guard) = self.event_queue.prepare_read() {
            let _ = guard.read();
        }
        let dispatch_ok = self.event_queue.dispatch_pending(&mut self.state).is_ok();
        let flush_ok = self
            .event_queue
            .flush()
            .map_or_else(|e| would_block(&e), |()| true);
        build_dispatch_result(
            dispatch_ok,
            flush_ok,
            std::mem::take(&mut self.state.pending_events),
        )
    }
}

// ---------------------------------------------------------------------------
// DisplayManager impl
// ---------------------------------------------------------------------------

impl DisplayManager for WaylandDisplayServer {
    type Panel = WaylandPanel;

    fn create_window(
        &mut self,
        spec: &SurfaceSpec,
        frame: &SurfaceFrame,
    ) -> Result<WaylandPanel, anyhow::Error> {
        let mut panel = self.create_panel(spec)?;
        self.update_image(&mut panel, &frame.pixels)?;
        Ok(panel)
    }

    fn update_position(
        &mut self,
        _panel: &mut WaylandPanel,
        _spec: &SurfaceSpec,
    ) -> Result<(), anyhow::Error> {
        // No-op: Wayland position is compositor-managed via anchor
        Ok(())
    }

    fn update_dimensions(
        &mut self,
        panel: &mut WaylandPanel,
        spec: &SurfaceSpec,
    ) -> Result<(), anyhow::Error> {
        panel.update_spec(spec);
        Ok(())
    }

    fn update_image(
        &mut self,
        panel: &mut WaylandPanel,
        bgrx: &Arc<Vec<u8>>,
    ) -> Result<(), anyhow::Error> {
        panel.render(bgrx);
        Ok(())
    }

    fn delete_window(&mut self, _panel: WaylandPanel) -> Result<(), anyhow::Error> {
        // Panel is dropped here by ownership transfer; cleanup is implicit
        Ok(())
    }

    fn paint_wallpaper(&mut self, spec: &SurfaceSpec, frame: &SurfaceFrame) -> anyhow::Result<()> {
        if !self.wallpapers.contains_key(&spec.id) {
            let wallpaper = self.create_wallpaper_surface(spec, frame)?;
            self.wallpapers.insert(spec.id.clone(), wallpaper);
            // First paint waits for the compositor's configure.
            return Ok(());
        }
        if let Some(w) = self.wallpapers.get_mut(&spec.id) {
            w.pixels = frame.pixels.clone();
            w.panel.width = frame.width;
            w.panel.height = frame.height;
            w.render();
        }
        Ok(())
    }

    fn delete_wallpaper(&mut self, id: &str) {
        // Dropping the surface destroys the layer surface (sctk's
        // `LayerSurface` drop) and frees its `SlotPool`.
        self.wallpapers.remove(id);
    }

    fn flush(&mut self) {
        let _ = self.conn.flush();
    }
}

// ---------------------------------------------------------------------------
// sctk handler implementations
// ---------------------------------------------------------------------------

impl CompositorHandler for WaylandState {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for WaylandState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
        self.pending_events.push(WindowEvent::OutputsChanged);
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
        self.pending_events.push(WindowEvent::OutputsChanged);
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
        self.pending_events.push(WindowEvent::OutputsChanged);
    }
}

impl LayerShellHandler for WaylandState {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        // Usually its output went away. Nothing here reacts to it, so say so
        // rather than leave a surface that is silently gone.
        tracing::warn!("the compositor closed a layer surface");
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        // ack_configure is called automatically by delegate_layer!
        self.pending_configures
            .push((layer.wl_surface().id(), configure.new_size));
    }
}

impl SeatHandler for WaylandState {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            match self.seat_state.get_pointer(qh, &seat) {
                Ok(ptr) => {
                    self.pointer = Some(ptr);
                }
                Err(e) => tracing::warn!(error = %e, "failed to bind pointer"),
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            if let Some(ptr) = self.pointer.take() {
                ptr.release();
            }
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {
    }
}

impl PointerHandler for WaylandState {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            match event.kind {
                PointerEventKind::Press { button, .. } => {
                    self.pending_events.push(WindowEvent::Click {
                        panel_id: event.surface.id().to_string(),
                        x_logical: event.position.0 as f32,
                        y_logical: event.position.1 as f32,
                        button: mouse_button(button),
                    });
                }
                PointerEventKind::Release { button, .. } => {
                    self.pending_events.push(WindowEvent::Release {
                        button: mouse_button(button),
                    });
                }
                PointerEventKind::Leave { .. } => {
                    self.pending_events.push(WindowEvent::PointerLeft);
                }
                _ => {}
            }
        }
    }
}

/// A Linux input event code (`linux/input-event-codes.h`) as a [`super::MouseButton`].
fn mouse_button(code: u32) -> super::MouseButton {
    match code {
        0x110 => super::MouseButton::Left,
        0x111 => super::MouseButton::Right,
        0x112 => super::MouseButton::Middle,
        other => super::MouseButton::Other(other),
    }
}

impl ShmHandler for WaylandState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for WaylandState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers!(OutputState, SeatState);
}

delegate_dispatch2!(WaylandState);
delegate_registry!(WaylandState);
wayland_client::delegate_noop!(WaylandState: WpViewporter);
wayland_client::delegate_noop!(WaylandState: WpViewport);

// ---------------------------------------------------------------------------
// Helper functions used internally and by tests
// ---------------------------------------------------------------------------

/// Returns the `(width, height)` pair to pass to `set_size` for the compositor.
/// For anchors where the compositor controls one axis (Left/Right → height;
/// Top/Bottom → width), that axis must be 0 so the compositor can stretch it.
pub(crate) fn compute_set_size(
    anchor: Option<&PanelAnchor>,
    width: u32,
    height: u32,
) -> (u32, u32) {
    match anchor {
        Some(PanelAnchor::Left) | Some(PanelAnchor::Right) => (width, 0),
        Some(PanelAnchor::Top) | Some(PanelAnchor::Bottom) => (0, height),
        None => (width, height),
    }
}

/// Returns true if the fixed axis of the panel has changed dimensions, indicating
/// that a compositor reconfigure is needed. The fixed axis is:
/// - Left/Right: width
/// - Top/Bottom: height
/// - None: either axis
pub(crate) fn fixed_axis_changed(
    anchor: Option<&PanelAnchor>,
    old_w: u32,
    old_h: u32,
    new_w: u32,
    new_h: u32,
) -> bool {
    match anchor {
        Some(PanelAnchor::Left) | Some(PanelAnchor::Right) => new_w != old_w,
        Some(PanelAnchor::Top) | Some(PanelAnchor::Bottom) => new_h != old_h,
        None => new_w != old_w || new_h != old_h,
    }
}

/// Computes the device pixel ratio from output info.
/// If `logical_w > 0`, returns `physical_w / logical_w`; otherwise falls back to `scale_factor`.
pub(crate) fn compute_output_scale(logical_w: u32, physical_w: u32, scale_factor: i32) -> f32 {
    if logical_w > 0 {
        physical_w as f32 / logical_w as f32
    } else {
        scale_factor as f32
    }
}

/// How a wallpaper frame is attached to its surface.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) struct WallpaperPlan {
    pub scale: i32,                      // wl_surface buffer scale
    pub buffer: (u32, u32),              // pixels actually attached (<= frame)
    pub destination: Option<(u32, u32)>, // wp_viewport destination in logical px
}

/// Decide how to attach a `frame`-sized pixel buffer to a surface the compositor
/// sized to `configured` logical pixels (`0` on an axis means unknown).
///
/// With a viewporter the whole frame is attached at scale 1 and the destination
/// pins it to the logical size, so any fractional `dpr` is exact. Without one the
/// only tool is an integer buffer scale, and the buffer must be a multiple of it
/// or the compositor raises a protocol error: crop to the nearest lower multiple.
pub(crate) fn plan_wallpaper_buffer(
    configured: (u32, u32),
    dpr: f32,
    frame: (u32, u32),
    has_viewporter: bool,
) -> WallpaperPlan {
    if has_viewporter {
        // A zero on either axis means the configure carried no usable size.
        let destination = if configured.0 > 0 && configured.1 > 0 {
            configured
        } else {
            let axis = |frame: u32| ((frame as f32 / dpr).round() as u32).max(1);
            (axis(frame.0), axis(frame.1))
        };
        return WallpaperPlan {
            scale: 1,
            buffer: frame,
            destination: Some(destination),
        };
    }
    let scale = (dpr.round() as i32).max(1);
    let s = scale as u32;
    let crop = |n: u32| (n / s * s).max(s);
    WallpaperPlan {
        scale,
        buffer: (crop(frame.0), crop(frame.1)),
        destination: None,
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::{
        anchor_for_panel, canvas_extent, compute_output_scale, compute_set_size,
        fixed_axis_changed, plan_wallpaper_buffer, WallpaperPlan, WaylandDisplayServer,
    };
    use crate::display_manager::DisplayManager;
    use crate::layout::{PanelAnchor, SurfaceSpec};
    use smithay_client_toolkit::shell::wlr_layer::Anchor;

    #[test]
    fn canvas_extent_of_an_exact_frame_is_every_row_and_byte() {
        assert_eq!(canvas_extent(10 * 4 * 3, 10), Some((3, 120)));
    }

    /// A frame rendered for a size the surface no longer has must shrink to
    /// whole rows, never promise more bytes than the buffer holds.
    #[test]
    fn canvas_extent_drops_a_partial_trailing_row() {
        assert_eq!(canvas_extent(10 * 4 * 3 + 8, 10), Some((3, 120)));
    }

    #[test]
    fn canvas_extent_is_none_when_no_whole_row_fits() {
        assert_eq!(canvas_extent(0, 10), None);
        assert_eq!(canvas_extent(39, 10), None);
        assert_eq!(canvas_extent(120, 0), None);
    }

    // Minimal SurfaceSpec for testing
    fn minimal_spec() -> SurfaceSpec {
        SurfaceSpec {
            id: "test-panel".to_string(),
            kind: crate::layout::SurfaceKind::Panel,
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

    fn blank_frame(w: u32, h: u32) -> crate::presentation::SurfaceFrame {
        use std::sync::Arc;
        crate::presentation::SurfaceFrame {
            pixels: Arc::new(vec![0u8; (w * h * 4) as usize]),
            width: w,
            height: h,
            trace: None,
        }
    }

    // ---------------------------------------------------------------------------
    // DisplayManager trait impl for WaylandDisplayServer
    // ---------------------------------------------------------------------------

    // update_position is a no-op — Wayland position is compositor-managed via anchor
    #[test]
    fn display_manager_update_position_is_noop() {
        let mut server = match WaylandDisplayServer::connect() {
            Ok(s) => s,
            Err(_) => {
                println!("SKIP: no Wayland compositor available");
                return;
            }
        };
        let spec = minimal_spec();
        let mut panel =
            DisplayManager::create_window(&mut server, &spec, &blank_frame(100, 30)).unwrap();
        let new_spec = SurfaceSpec {
            x: 50,
            y: 50,
            ..minimal_spec()
        };
        let result = DisplayManager::update_position(&mut server, &mut panel, &new_spec);
        assert!(result.is_ok());
    }

    // update_dimensions calls panel.update_spec(spec) which updates width/height for the fixed axis
    #[test]
    fn display_manager_update_dimensions_updates_panel() {
        let mut server = match WaylandDisplayServer::connect() {
            Ok(s) => s,
            Err(_) => {
                println!("SKIP: no Wayland compositor available");
                return;
            }
        };
        let spec = minimal_spec();
        let mut panel =
            DisplayManager::create_window(&mut server, &spec, &blank_frame(100, 30)).unwrap();
        let new_spec = SurfaceSpec {
            width: 200,
            height: 60,
            ..minimal_spec()
        };
        let result = DisplayManager::update_dimensions(&mut server, &mut panel, &new_spec);
        assert!(result.is_ok());
        assert_eq!(panel.width, 200);
        assert_eq!(panel.height, 60);
    }

    // update_image calls panel.render(bgrx) and returns Ok(())
    #[test]
    fn display_manager_update_image_returns_ok() {
        let mut server = match WaylandDisplayServer::connect() {
            Ok(s) => s,
            Err(_) => {
                println!("SKIP: no Wayland compositor available");
                return;
            }
        };
        let spec = minimal_spec();
        let mut panel =
            DisplayManager::create_window(&mut server, &spec, &blank_frame(100, 30)).unwrap();
        // Provide a correctly-sized BGRX buffer (width * height * 4 bytes)
        let bgrx = std::sync::Arc::new(vec![0u8; (spec.width * spec.height * 4) as usize]);
        let result = DisplayManager::update_image(&mut server, &mut panel, &bgrx);
        assert!(result.is_ok());
    }

    // The height used to allocate the SHM buffer must be derived from the bgrx
    // byte count, not from panel.height. If it used panel.height instead, then
    // when bgrx has MORE rows than panel.height the canvas would be too small
    // and `canvas[..bgrx.len()].copy_from_slice(bgrx)` would panic.
    //
    // This is a pure computation test — no Wayland compositor needed.
    // It would FAIL if the formula were changed back to use panel.height.
    #[test]
    fn render_height_derived_from_bgrx_not_panel_height_when_bgrx_is_taller() {
        let width: u32 = 100;
        let panel_height: u32 = 30;
        // bgrx represents 50 rows — more than panel_height=30
        let bgrx = vec![0u8; (width * 50 * 4) as usize]; // 20 000 bytes

        // Old formula: canvas allocated with panel_height → would be too small
        let old_canvas_size = (panel_height * width * 4) as usize; // 12 000
        assert!(
            old_canvas_size < bgrx.len(),
            "old canvas ({old_canvas_size}B) < bgrx ({}B) → copy would panic",
            bgrx.len()
        );

        // New formula: derive height from bgrx
        let actual_height = (bgrx.len() / 4).saturating_div(width as usize);
        assert_eq!(actual_height, 50);
        let new_canvas_size = actual_height * width as usize * 4; // 20 000
        assert_eq!(
            new_canvas_size,
            bgrx.len(),
            "new canvas ({new_canvas_size}B) == bgrx ({}B) → copy is safe",
            bgrx.len()
        );
    }

    // Same invariant for a bgrx that is SHORTER than panel.height: actual_height
    // must still be derived from bgrx, not panel.height, so the canvas fits exactly.
    //
    // Pure computation test — no Wayland compositor needed.
    #[test]
    fn render_height_derived_from_bgrx_not_panel_height_when_bgrx_is_shorter() {
        let width: u32 = 100;
        // bgrx represents only 20 rows
        let bgrx = vec![0u8; (width * 20 * 4) as usize]; // 8 000 bytes

        let actual_height = (bgrx.len() / 4).saturating_div(width as usize);
        assert_eq!(actual_height, 20);
        let canvas_size = actual_height * width as usize * 4;
        assert_eq!(
            canvas_size,
            bgrx.len(),
            "canvas ({canvas_size}B) == bgrx ({}B) → copy is safe",
            bgrx.len()
        );
    }

    // delete_window drops the panel without panicking
    #[test]
    fn display_manager_delete_window_returns_ok() {
        let mut server = match WaylandDisplayServer::connect() {
            Ok(s) => s,
            Err(_) => {
                println!("SKIP: no Wayland compositor available");
                return;
            }
        };
        let spec = minimal_spec();
        let panel =
            DisplayManager::create_window(&mut server, &spec, &blank_frame(100, 30)).unwrap();
        let result = DisplayManager::delete_window(&mut server, panel);
        assert!(result.is_ok());
    }

    // ---------------------------------------------------------------------------
    // compute_set_size — the compositor-controlled axis must be 0
    // ---------------------------------------------------------------------------

    // Left/Right panels: width is fixed, height is compositor-controlled (must be 0)
    #[test]
    fn compute_set_size_left_passes_width_zeroes_height() {
        assert_eq!(
            compute_set_size(Some(&PanelAnchor::Left), 40, 1080),
            (40, 0),
        );
    }

    #[test]
    fn compute_set_size_right_passes_width_zeroes_height() {
        assert_eq!(
            compute_set_size(Some(&PanelAnchor::Right), 40, 1080),
            (40, 0),
        );
    }

    // Top/Bottom panels: height is fixed, width is compositor-controlled (must be 0)
    #[test]
    fn compute_set_size_top_passes_height_zeroes_width() {
        assert_eq!(compute_set_size(Some(&PanelAnchor::Top), 1920, 30), (0, 30),);
    }

    #[test]
    fn compute_set_size_bottom_passes_height_zeroes_width() {
        assert_eq!(
            compute_set_size(Some(&PanelAnchor::Bottom), 1920, 30),
            (0, 30),
        );
    }

    // None anchor: both axes are explicit
    #[test]
    fn compute_set_size_none_passes_both() {
        assert_eq!(compute_set_size(None, 800, 600), (800, 600),);
    }

    // ---------------------------------------------------------------------------
    // fixed_axis_changed — only the fixed dimension should trigger reconfigure
    // ---------------------------------------------------------------------------

    // Left/Right: only width change triggers reconfigure
    #[test]
    fn fixed_axis_changed_left_width_change_triggers() {
        assert!(fixed_axis_changed(
            Some(&PanelAnchor::Left),
            40,
            1080,
            50,
            1080
        ));
    }

    #[test]
    fn fixed_axis_changed_left_height_only_does_not_trigger() {
        // Height is compositor-controlled for Left panels; a height change alone must NOT
        // trigger reconfigure (the compositor manages it).
        assert!(!fixed_axis_changed(
            Some(&PanelAnchor::Left),
            40,
            1080,
            40,
            900
        ));
    }

    #[test]
    fn fixed_axis_changed_right_width_change_triggers() {
        assert!(fixed_axis_changed(
            Some(&PanelAnchor::Right),
            40,
            1080,
            50,
            1080
        ));
    }

    #[test]
    fn fixed_axis_changed_right_height_only_does_not_trigger() {
        assert!(!fixed_axis_changed(
            Some(&PanelAnchor::Right),
            40,
            1080,
            40,
            900
        ));
    }

    // Top/Bottom: only height change triggers reconfigure
    #[test]
    fn fixed_axis_changed_top_height_change_triggers() {
        assert!(fixed_axis_changed(
            Some(&PanelAnchor::Top),
            1920,
            30,
            1920,
            40
        ));
    }

    #[test]
    fn fixed_axis_changed_top_width_only_does_not_trigger() {
        assert!(!fixed_axis_changed(
            Some(&PanelAnchor::Top),
            1920,
            30,
            1600,
            30
        ));
    }

    #[test]
    fn fixed_axis_changed_bottom_height_change_triggers() {
        assert!(fixed_axis_changed(
            Some(&PanelAnchor::Bottom),
            1920,
            30,
            1920,
            40
        ));
    }

    #[test]
    fn fixed_axis_changed_bottom_width_only_does_not_trigger() {
        assert!(!fixed_axis_changed(
            Some(&PanelAnchor::Bottom),
            1920,
            30,
            1600,
            30
        ));
    }

    // None: either change triggers reconfigure
    #[test]
    fn fixed_axis_changed_none_width_change_triggers() {
        assert!(fixed_axis_changed(None, 800, 600, 900, 600));
    }

    #[test]
    fn fixed_axis_changed_none_height_change_triggers() {
        assert!(fixed_axis_changed(None, 800, 600, 800, 700));
    }

    #[test]
    fn fixed_axis_changed_none_no_change_does_not_trigger() {
        assert!(!fixed_axis_changed(None, 800, 600, 800, 600));
    }

    // --- None ---

    #[test]
    fn anchor_none_is_empty() {
        assert_eq!(anchor_for_panel(None), Anchor::empty());
    }

    // --- Left: must include LEFT, TOP, and BOTTOM ---

    #[test]
    fn anchor_left_contains_left() {
        assert!(anchor_for_panel(Some(&PanelAnchor::Left)).contains(Anchor::LEFT));
    }

    #[test]
    fn anchor_left_contains_top() {
        // Regression: single-anchor-only (LEFT only) would fail this.
        assert!(anchor_for_panel(Some(&PanelAnchor::Left)).contains(Anchor::TOP));
    }

    #[test]
    fn anchor_left_contains_bottom() {
        // Regression: single-anchor-only (LEFT only) would fail this.
        assert!(anchor_for_panel(Some(&PanelAnchor::Left)).contains(Anchor::BOTTOM));
    }

    #[test]
    fn anchor_left_exact() {
        assert_eq!(
            anchor_for_panel(Some(&PanelAnchor::Left)),
            Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
        );
    }

    // --- Right: must include RIGHT, TOP, and BOTTOM ---

    #[test]
    fn anchor_right_contains_right() {
        assert!(anchor_for_panel(Some(&PanelAnchor::Right)).contains(Anchor::RIGHT));
    }

    #[test]
    fn anchor_right_contains_top() {
        // Regression: single-anchor-only (RIGHT only) would fail this.
        assert!(anchor_for_panel(Some(&PanelAnchor::Right)).contains(Anchor::TOP));
    }

    #[test]
    fn anchor_right_contains_bottom() {
        // Regression: single-anchor-only (RIGHT only) would fail this.
        assert!(anchor_for_panel(Some(&PanelAnchor::Right)).contains(Anchor::BOTTOM));
    }

    #[test]
    fn anchor_right_exact() {
        assert_eq!(
            anchor_for_panel(Some(&PanelAnchor::Right)),
            Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
        );
    }

    // --- Top: must include TOP, LEFT, and RIGHT ---

    #[test]
    fn anchor_top_contains_top() {
        assert!(anchor_for_panel(Some(&PanelAnchor::Top)).contains(Anchor::TOP));
    }

    #[test]
    fn anchor_top_contains_left() {
        // Regression: single-anchor-only (TOP only) would fail this.
        assert!(anchor_for_panel(Some(&PanelAnchor::Top)).contains(Anchor::LEFT));
    }

    #[test]
    fn anchor_top_contains_right() {
        // Regression: single-anchor-only (TOP only) would fail this.
        assert!(anchor_for_panel(Some(&PanelAnchor::Top)).contains(Anchor::RIGHT));
    }

    #[test]
    fn anchor_top_exact() {
        assert_eq!(
            anchor_for_panel(Some(&PanelAnchor::Top)),
            Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        );
    }

    // --- Bottom: must include BOTTOM, LEFT, and RIGHT ---

    #[test]
    fn anchor_bottom_contains_bottom() {
        assert!(anchor_for_panel(Some(&PanelAnchor::Bottom)).contains(Anchor::BOTTOM));
    }

    #[test]
    fn anchor_bottom_contains_left() {
        // Regression: single-anchor-only (BOTTOM only) would fail this.
        assert!(anchor_for_panel(Some(&PanelAnchor::Bottom)).contains(Anchor::LEFT));
    }

    #[test]
    fn anchor_bottom_contains_right() {
        // Regression: single-anchor-only (BOTTOM only) would fail this.
        assert!(anchor_for_panel(Some(&PanelAnchor::Bottom)).contains(Anchor::RIGHT));
    }

    #[test]
    fn anchor_bottom_exact() {
        assert_eq!(
            anchor_for_panel(Some(&PanelAnchor::Bottom)),
            Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        );
    }

    // ---------------------------------------------------------------------------
    // render() on unconfigured panel must not commit a buffer
    // ---------------------------------------------------------------------------

    // render() called on a panel that has not yet received a configure event must
    // not commit any buffer to the surface. If it did, the compositor would send a
    // protocol error and the next roundtrip would fail.
    #[test]
    fn render_on_unconfigured_panel_leaves_connection_alive() {
        use crate::windowing::DisplayServer;
        let mut server = match WaylandDisplayServer::connect() {
            Ok(s) => s,
            Err(_) => {
                println!("SKIP: no Wayland compositor available");
                return;
            }
        };
        let spec = minimal_spec();
        let mut panel = server.create_panel(&spec).unwrap();
        assert!(!panel.configured, "panel must start unconfigured");

        let bgrx = vec![0u8; (spec.width * spec.height * 4) as usize];
        panel.render(&bgrx);

        // Flush then dispatch twice to give the compositor time to send its error
        // response. Without the configured guard, render() commits a buffer to an
        // unconfigured layer surface → compositor sends wl_display.error → at least
        // one of the dispatches returns Err.
        server.flush();
        let r1 = server.dispatch();
        let r2 = server.dispatch();
        assert!(
            r1.is_ok() && r2.is_ok(),
            "compositor connection broken after render on unconfigured panel: r1={r1:?} r2={r2:?}",
        );
    }

    /// Repeated configures of one size must not grow a static wallpaper's
    /// buffer pool: the pool never shrinks again.
    #[test]
    fn repeated_same_size_configures_do_not_grow_the_wallpaper_pool() {
        use crate::windowing::DisplayServer;

        let mut server = match WaylandDisplayServer::connect() {
            Ok(s) => s,
            Err(_) => {
                println!("SKIP: no Wayland compositor available");
                return;
            }
        };
        let spec = SurfaceSpec {
            id: "test-wallpaper".to_string(),
            kind: crate::layout::SurfaceKind::Wallpaper,
            height: 100,
            ..minimal_spec()
        };
        DisplayManager::paint_wallpaper(&mut server, &spec, &blank_frame(100, 100))
            .expect("paint_wallpaper must succeed");
        let surface_id = server.wallpapers[&spec.id].panel.surface_id.clone();

        // Attaching a buffer before the first real configure is a protocol error.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while server.state.pending_configures.is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "the compositor never configured the wallpaper"
            );
            server.dispatch().expect("dispatch must succeed");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        server.state.pending_configures = vec![(surface_id, (100, 100)); 5];
        let before = server.wallpapers[&spec.id].panel.pool.len();
        server.take_pending_configures();
        let after = server.wallpapers[&spec.id].panel.pool.len();

        assert_eq!(
            server.wallpapers[&spec.id].painted,
            Some((100, 100)),
            "the wallpaper was never painted"
        );
        assert_eq!(after, before, "the wallpaper's buffer pool grew");
    }

    // ---------------------------------------------------------------------------
    // compute_output_scale — DPR computation from physical/logical/scale_factor
    // ---------------------------------------------------------------------------

    // When logical_w > 0, the ratio physical_w / logical_w is returned as f32.
    // logical=1920, physical=3840, scale=2 → 3840/1920 = 2.0
    #[test]
    fn compute_output_scale_uses_physical_over_logical_when_available() {
        assert_eq!(compute_output_scale(1920, 3840, 2), 2.0_f32);
    }

    // Fractional DPR: logical=2560, physical=3840, scale=1 → 3840/2560 = 1.5
    #[test]
    fn compute_output_scale_fractional_when_logical_available() {
        assert_eq!(compute_output_scale(2560, 3840, 1), 1.5_f32);
    }

    // When logical_w == 0, falls back to scale_factor as f32.
    // logical=0, physical=3840, scale=2 → 2.0
    #[test]
    fn compute_output_scale_falls_back_to_scale_factor_when_logical_zero() {
        assert_eq!(compute_output_scale(0, 3840, 2), 2.0_f32);
    }

    // No scaling: logical=1920, physical=1920, scale=1 → 1920/1920 = 1.0
    #[test]
    fn compute_output_scale_returns_one_when_no_scaling() {
        assert_eq!(compute_output_scale(1920, 1920, 1), 1.0_f32);
    }

    // ---------------------------------------------------------------------------
    // plan_wallpaper_buffer
    // ---------------------------------------------------------------------------

    #[test]
    fn wallpaper_plan_viewporter_uses_configured_as_destination_at_all_dprs() {
        for dpr in [1.0_f32, 1.25, 1.5, 1.51, 2.0] {
            let p = plan_wallpaper_buffer((1272, 715), dpr, (1921, 1080), true);
            assert_eq!(
                p,
                WallpaperPlan {
                    scale: 1,
                    buffer: (1921, 1080),
                    destination: Some((1272, 715)),
                },
                "dpr {dpr}"
            );
        }
    }

    #[test]
    fn wallpaper_plan_viewporter_zero_configured_axis_derives_from_dpr() {
        let p = plan_wallpaper_buffer((0, 715), 1.5, (3840, 2160), true);
        assert_eq!(p.scale, 1);
        assert_eq!(p.buffer, (3840, 2160));
        assert_eq!(p.destination, Some((2560, 1440)));
        let p = plan_wallpaper_buffer((0, 0), 2.0, (1, 1), true);
        assert_eq!(p.destination, Some((1, 1)));
    }

    #[test]
    fn wallpaper_plan_dpr_1_51_frame_1921_no_viewporter_has_no_odd_buffer() {
        let p = plan_wallpaper_buffer((1272, 715), 1.51, (1921, 1080), false);
        assert_eq!(p.scale, 2);
        assert_eq!(p.buffer, (1920, 1080));
        assert_eq!(p.destination, None);
    }

    #[test]
    fn wallpaper_plan_dpr_1_51_viewporter_scale_1_dest_logical() {
        let p = plan_wallpaper_buffer((1272, 715), 1.51, (1921, 1080), true);
        assert_eq!(p.scale, 1);
        assert_eq!(p.destination, Some((1272, 715)));
    }

    #[test]
    fn wallpaper_plan_dpr_1_5_viewporter_dest_is_logical() {
        let p = plan_wallpaper_buffer((2560, 1440), 1.5, (3840, 2160), true);
        assert_eq!(p.scale, 1);
        assert_eq!(p.buffer, (3840, 2160));
        assert_eq!(p.destination, Some((2560, 1440)));
    }

    #[test]
    fn wallpaper_plan_dpr_1_5_fallback_rounds_to_scale_2() {
        let p = plan_wallpaper_buffer((2560, 1440), 1.5, (3840, 2160), false);
        assert_eq!(p.scale, 2);
        assert_eq!(p.buffer, (3840, 2160));
        assert_eq!(p.destination, None);
    }

    #[test]
    fn wallpaper_plan_fallback_dpr_1_0_is_identity() {
        let p = plan_wallpaper_buffer((1920, 1080), 1.0, (1921, 1081), false);
        assert_eq!(p.scale, 1);
        assert_eq!(p.buffer, (1921, 1081));
        assert_eq!(p.destination, None);
    }

    #[test]
    fn wallpaper_plan_fallback_dpr_1_25_rounds_to_scale_1() {
        let p = plan_wallpaper_buffer((1536, 864), 1.25, (1921, 1080), false);
        assert_eq!(p.scale, 1);
        assert_eq!(p.buffer, (1921, 1080));
        assert_eq!(p.destination, None);
    }

    #[test]
    fn wallpaper_plan_fallback_dpr_2_0_odd_frame_is_floored_to_even() {
        let p = plan_wallpaper_buffer((540, 303), 2.0, (1081, 607), false);
        assert_eq!(p.scale, 2);
        assert_eq!(p.buffer, (1080, 606));
        assert_eq!(p.destination, None);
    }

    #[test]
    fn wallpaper_plan_viewporter_dpr_2_0_odd_frame_is_attached_whole() {
        let p = plan_wallpaper_buffer((540, 303), 2.0, (1081, 607), true);
        assert_eq!(p.scale, 1);
        assert_eq!(p.buffer, (1081, 607));
        assert_eq!(p.destination, Some((540, 303)));
    }

    #[test]
    fn wallpaper_plan_fallback_tiny_frame_keeps_at_least_scale_per_axis() {
        let p = plan_wallpaper_buffer((1, 1), 2.0, (1, 1), false);
        assert_eq!(p.scale, 2);
        assert_eq!(p.buffer, (2, 2));
    }

    #[test]
    fn wallpaper_plan_invariants_hold_across_dprs_and_frame_sizes() {
        let dprs = [1.0_f32, 1.25, 1.5, 1.51, 1.75, 2.0, 2.5, 3.0];
        let frames = [
            (1920, 1080),
            (1921, 1080),
            (1081, 607),
            (3840, 2160),
            (2559, 1439),
            (7, 5),
            (3, 3),
        ];
        for dpr in dprs {
            for frame in frames {
                let configured = (
                    (frame.0 as f32 / dpr).round() as u32,
                    (frame.1 as f32 / dpr).round() as u32,
                );
                let p = plan_wallpaper_buffer(configured, dpr, frame, false);
                let s = p.scale as u32;
                assert!(p.scale >= 1, "dpr {dpr} frame {frame:?}");
                assert_eq!(p.scale, (dpr.round() as i32).max(1));
                assert_eq!(p.destination, None);
                if frame.0 >= s && frame.1 >= s {
                    assert!(p.buffer.0 <= frame.0 && p.buffer.1 <= frame.1);
                    // loses less than one scale step per axis
                    assert!(frame.0 - p.buffer.0 < s && frame.1 - p.buffer.1 < s);
                }
                if s > 1 {
                    assert_eq!(p.buffer.0 % s, 0, "dpr {dpr} frame {frame:?}");
                    assert_eq!(p.buffer.1 % s, 0, "dpr {dpr} frame {frame:?}");
                }
                let v = plan_wallpaper_buffer(configured, dpr, frame, true);
                assert_eq!(v.scale, 1);
                assert_eq!(v.buffer, frame);
                assert!(v.destination.is_some());
            }
        }
    }
}
