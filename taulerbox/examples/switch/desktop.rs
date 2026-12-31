//! One machine's desktop, received over Wayland.
//!
//! taulerbox is the server and the machine's Sway is an ordinary client of it, exactly as
//! when Sway runs in a window on another desktop. How the connection gets out of the
//! machine (Waypipe over SSH, a shared graphics card, nothing at all for a local Sway) is
//! invisible here: this file only sees a Unix socket.
//!
//! Every machine gets a Wayland display of its own, so one machine cannot see that another
//! exists. Everything outside this file goes through [`Desktop`], and that is the part to
//! replace when pictures arrive some other way, as they probably must on a Mac.
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
use smithay::input::keyboard::{FilterResult, KeyboardHandle, Keycode, XkbConfig};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent, PointerHandle,
};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::{
    wl_buffer::WlBuffer, wl_callback::WlCallback, wl_seat::WlSeat, wl_shm, wl_surface::WlSurface,
};
use smithay::reexports::wayland_server::{Client, Display, ListeningSocket};
use smithay::utils::{Serial, SERIAL_COUNTER};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    with_states, BufferAssignment, CompositorClientState, CompositorHandler, CompositorState,
    Damage, SurfaceAttributes,
};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::shm::{with_buffer_contents, ShmHandler, ShmState};
use smithay::{delegate_compositor, delegate_seat, delegate_shm, delegate_xdg_shell};

/// `x, y, width, height` in pixels.
pub type Area = (u32, u32, u32, u32);

/// The part of a frame that differs from what was last taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changed {
    Everything,
    Areas(Vec<Area>),
}

pub struct Desktop {
    display: Display<State>,
    listener: ListeningSocket,
    state: State,
    keyboard: KeyboardHandle<State>,
    pointer: PointerHandle<State>,
    buttons: Vec<u32>,
    started: Instant,
}

struct State {
    compositor: CompositorState,
    xdg_shell: XdgShellState,
    shm: ShmState,
    seats: SeatState<Self>,
    size: (u32, u32),
    toplevel: Option<ToplevelSurface>,
    /// The newest frame, kept until a newer one replaces it. That is what lets a hidden
    /// machine be shown again without waiting for it to draw.
    frame: Option<WlBuffer>,
    changed: Changed,
    /// Sway draws its next frame only after these are answered.
    callbacks: Vec<WlCallback>,
    frames: u64,
}

impl Desktop {
    pub fn listen(socket: PathBuf, size: (u32, u32)) -> anyhow::Result<Self> {
        let display: Display<State> = Display::new()?;
        let handle = display.handle();
        let mut seats = SeatState::new();
        let mut seat = seats.new_wl_seat(&handle, "taulerbox");
        // The default configuration honours XKB_DEFAULT_LAYOUT and its siblings.
        let keyboard = seat.add_keyboard(XkbConfig::default(), 300, 40)?;
        let pointer = seat.add_pointer();
        let state = State {
            compositor: CompositorState::new::<State>(&handle),
            xdg_shell: XdgShellState::new::<State>(&handle),
            shm: ShmState::new::<State>(&handle, []),
            seats,
            size,
            toplevel: None,
            frame: None,
            changed: Changed::Everything,
            callbacks: Vec::new(),
            frames: 0,
        };
        Ok(Self {
            display,
            listener: ListeningSocket::bind_absolute(socket)?,
            state,
            keyboard,
            pointer,
            buttons: Vec::new(),
            started: Instant::now(),
        })
    }

    /// What to wait on: readable means [`Desktop::dispatch`] has work.
    pub fn wait_fds(&mut self) -> std::io::Result<[std::os::fd::OwnedFd; 2]> {
        use std::os::fd::AsFd;
        Ok([
            self.listener.as_fd().try_clone_to_owned()?,
            self.display.backend().poll_fd().try_clone_to_owned()?,
        ])
    }

    /// Handles everything the machine has sent.
    pub fn dispatch(&mut self) -> std::io::Result<()> {
        while let Some(stream) = self.listener.accept()? {
            self.display
                .handle()
                .insert_client(stream, Arc::new(ClientState::default()))?;
        }
        self.display.dispatch_clients(&mut self.state)?;
        self.display.flush_clients()
    }

    pub fn flush(&mut self) {
        if let Err(e) = self.display.flush_clients() {
            tracing::warn!("could not send to a machine: {e}");
        }
    }

    pub fn connected(&self) -> bool {
        self.state.toplevel.is_some()
    }

    /// How many frames have arrived so far.
    pub fn frames(&self) -> u64 {
        self.state.frames
    }

    /// Lets the machine draw its next frame. Withholding this is what makes a hidden
    /// machine cost nothing: Sway and the apps in it all wait.
    pub fn allow_next_frame(&mut self) {
        let time = self.time();
        for callback in self.state.callbacks.drain(..) {
            callback.done(time);
        }
    }

    pub fn wants_next_frame(&self) -> bool {
        !self.state.callbacks.is_empty()
    }

    pub fn resize(&mut self, size: (u32, u32)) {
        self.state.size = size;
        if let Some(toplevel) = &self.state.toplevel {
            toplevel.with_pending_state(|state| {
                state.size = Some((size.0 as i32, size.1 as i32).into());
            });
            toplevel.send_pending_configure();
        }
    }

    /// Which part of the frame changed since the last call.
    pub fn take_changed(&mut self) -> Changed {
        std::mem::replace(&mut self.state.changed, Changed::Areas(Vec::new()))
    }

    /// Copies `areas` of the newest frame into `target` (a `width * height` buffer of
    /// `0RGB`), at 1:1. Returns the number of pixels copied, `None` with no frame to copy.
    pub fn copy_frame(
        &self,
        target: &mut [u32],
        (width, height): (u32, u32),
        areas: &[Area],
    ) -> Option<u64> {
        let frame = self.state.frame.as_ref()?;
        with_buffer_contents(frame, |pool, pool_len, data| {
            if !matches!(
                data.format,
                wl_shm::Format::Xrgb8888 | wl_shm::Format::Argb8888
            ) {
                return None;
            }
            let (offset, stride) = (data.offset as usize, data.stride as usize);
            let bounds = (width.min(data.width as u32), height.min(data.height as u32));
            let mut copied = 0;
            for area in areas {
                let Some((x, y, w, h)) = clip(*area, bounds) else {
                    continue;
                };
                for row in y..y + h {
                    let from = offset + row as usize * stride + x as usize * 4;
                    let to = row as usize * width as usize + x as usize;
                    let row = target.get_mut(to..to + w as usize)?;
                    if from + row.len() * 4 > pool_len {
                        return None;
                    }
                    // SAFETY: the source range is inside the pool (checked above) and the
                    // destination is a live slice of the same byte length. The machine can
                    // write to the pool meanwhile, so it is never made into a reference.
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            pool.add(from),
                            row.as_mut_ptr().cast::<u8>(),
                            row.len() * 4,
                        );
                    }
                    copied += w as u64;
                }
            }
            Some(copied)
        })
        .ok()
        .flatten()
    }

    /// Gives this machine the keyboard, with `held` keys already down, or takes it away.
    pub fn focus_keyboard(&mut self, held: Option<&[u32]>) {
        let pressed: Vec<Keycode> = self.keyboard.pressed_keys().into_iter().collect();
        for key in pressed {
            self.send_key(key, KeyState::Released);
        }
        let surface = held.and(self.surface());
        let keyboard = self.keyboard.clone();
        keyboard.set_focus(&mut self.state, surface, SERIAL_COUNTER.next_serial());
        for code in held.unwrap_or_default() {
            self.key(*code, true);
        }
    }

    /// `code` is a Linux input event code.
    pub fn key(&mut self, code: u32, pressed: bool) {
        // XKB counts keys from 8.
        let keycode = Keycode::new(code + 8);
        if self.keyboard.pressed_keys().contains(&keycode) == pressed {
            return;
        }
        let state = if pressed {
            KeyState::Pressed
        } else {
            KeyState::Released
        };
        self.send_key(keycode, state);
    }

    fn send_key(&mut self, keycode: Keycode, key_state: KeyState) {
        let time = self.time();
        let keyboard = self.keyboard.clone();
        keyboard.input::<(), _>(
            &mut self.state,
            keycode,
            key_state,
            SERIAL_COUNTER.next_serial(),
            time,
            |_, _, _| FilterResult::Forward,
        );
    }

    /// Moves the pointer to `position`, or out of this machine with `None`.
    pub fn pointer_to(&mut self, position: Option<(f64, f64)>) {
        if position.is_none() {
            for button in std::mem::take(&mut self.buttons) {
                self.send_button(button, false);
            }
        }
        let focus = position.and(self.surface()).map(|s| (s, (0., 0.).into()));
        let event = MotionEvent {
            location: position.unwrap_or_default().into(),
            serial: SERIAL_COUNTER.next_serial(),
            time: self.time(),
        };
        let pointer = self.pointer.clone();
        pointer.motion(&mut self.state, focus, &event);
        pointer.frame(&mut self.state);
    }

    /// `code` is a Linux input event code.
    pub fn button(&mut self, code: u32, pressed: bool) {
        if self.buttons.contains(&code) == pressed {
            return;
        }
        if pressed {
            self.buttons.push(code);
        } else {
            self.buttons.retain(|b| *b != code);
        }
        self.send_button(code, pressed);
    }

    fn send_button(&mut self, button: u32, pressed: bool) {
        let event = ButtonEvent {
            serial: SERIAL_COUNTER.next_serial(),
            time: self.time(),
            button,
            state: if pressed {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            },
        };
        let pointer = self.pointer.clone();
        pointer.button(&mut self.state, &event);
        pointer.frame(&mut self.state);
    }

    /// Scrolls by wheel notches; positive is right and down.
    pub fn scroll_notches(&mut self, x: f64, y: f64) {
        let mut frame = AxisFrame::new(self.time()).source(AxisSource::Wheel);
        for (axis, notches) in [(Axis::Horizontal, x), (Axis::Vertical, y)] {
            if notches != 0. {
                frame = frame
                    .value(axis, notches * 15.)
                    .v120(axis, (notches * 120.) as i32);
            }
        }
        self.scroll(frame);
    }

    /// Scrolls by pixels, as a touchpad does; positive is right and down.
    pub fn scroll_pixels(&mut self, x: f64, y: f64) {
        let mut frame = AxisFrame::new(self.time()).source(AxisSource::Continuous);
        for (axis, pixels) in [(Axis::Horizontal, x), (Axis::Vertical, y)] {
            if pixels != 0. {
                frame = frame.value(axis, pixels);
            }
        }
        self.scroll(frame);
    }

    fn scroll(&mut self, frame: AxisFrame) {
        let pointer = self.pointer.clone();
        pointer.axis(&mut self.state, frame);
        pointer.frame(&mut self.state);
    }

    fn surface(&self) -> Option<WlSurface> {
        Some(self.state.toplevel.as_ref()?.wl_surface().clone())
    }

    fn time(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }
}

/// The part of `area` inside a `width x height` picture, `None` when nothing is.
fn clip((x, y, w, h): Area, (width, height): (u32, u32)) -> Option<Area> {
    let right = x.saturating_add(w).min(width);
    let bottom = y.saturating_add(h).min(height);
    (x < right && y < bottom).then(|| (x, y, right - x, bottom - y))
}

/// A damage rectangle as an [`Area`]. A client may damage outside its own surface, and Sway
/// does so on purpose with "everything" as `i32::MAX`.
fn damaged_area(x: i32, y: i32, w: i32, h: i32) -> Area {
    let right = x.saturating_add(w).max(0) as u32;
    let bottom = y.saturating_add(h).max(0) as u32;
    let (x, y) = (x.max(0) as u32, y.max(0) as u32);
    (x, y, right.saturating_sub(x), bottom.saturating_sub(y))
}

#[derive(Default)]
struct ClientState {
    compositor: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _client: ClientId) {}
    fn disconnected(&self, _client: ClientId, reason: DisconnectReason) {
        tracing::info!("a machine's desktop disconnected: {reason:?}");
    }
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ClientState>()
            .expect("every client is inserted with a ClientState")
            .compositor
    }

    fn commit(&mut self, surface: &WlSurface) {
        let (buffer, damage, callbacks) = with_states(surface, |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            let attributes = attributes.current();
            (
                attributes.buffer.take(),
                std::mem::take(&mut attributes.damage),
                std::mem::take(&mut attributes.frame_callbacks),
            )
        });
        let is_desktop = (self.toplevel.as_ref()).is_some_and(|t| t.wl_surface() == surface);
        if !is_desktop {
            // Sway's cursor, the only other surface it makes. The host's own cursor is shown
            // in its place, so that it never lags behind the hand.
            if let Some(BufferAssignment::NewBuffer(buffer)) = buffer {
                buffer.release();
            }
            callbacks.into_iter().for_each(|c| c.done(0));
            return;
        }
        self.callbacks.extend(callbacks);
        if let Changed::Areas(areas) = &mut self.changed {
            areas.extend(damage.iter().map(|damage| match damage {
                Damage::Surface(r) => damaged_area(r.loc.x, r.loc.y, r.size.w, r.size.h),
                Damage::Buffer(r) => damaged_area(r.loc.x, r.loc.y, r.size.w, r.size.h),
            }));
        }
        match buffer {
            Some(BufferAssignment::NewBuffer(buffer)) => {
                match self.frame.replace(buffer.clone()) {
                    Some(old) if old != buffer => old.release(),
                    Some(_) => {}
                    // Sway starts at its own default size whatever it was first told, and
                    // listens only once it is up. So it is told again.
                    None => {
                        if let Some(toplevel) = &self.toplevel {
                            toplevel.send_configure();
                        }
                    }
                }
                self.frames += 1;
            }
            Some(BufferAssignment::Removed) => self.frame = None,
            None => {}
        }
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell
    }

    fn new_toplevel(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| {
            state.states.set(xdg_toplevel::State::Activated);
            state.states.set(xdg_toplevel::State::Fullscreen);
            state.size = Some((self.size.0 as i32, self.size.1 as i32).into());
        });
        toplevel.send_configure();
        self.toplevel = Some(toplevel);
        self.changed = Changed::Everything;
    }

    fn toplevel_destroyed(&mut self, toplevel: ToplevelSurface) {
        if self.toplevel.as_ref() == Some(&toplevel) {
            self.toplevel = None;
            self.frame = None;
            self.callbacks.clear();
        }
    }

    // A nested Sway opens one window per output and never a popup.
    fn new_popup(&mut self, _surface: PopupSurface, _positioner: PositionerState) {}
    fn grab(&mut self, _surface: PopupSurface, _seat: WlSeat, _serial: Serial) {}
    fn reposition_request(
        &mut self,
        _surface: PopupSurface,
        _positioner: PositionerState,
        _token: u32,
    ) {
    }
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seats
    }
    fn focus_changed(&mut self, _seat: &Seat<Self>, _focused: Option<&WlSurface>) {}
    fn cursor_image(&mut self, _seat: &Seat<Self>, _image: CursorImageStatus) {}
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, buffer: &WlBuffer) {
        if self.frame.as_ref() == Some(buffer) {
            self.frame = None;
        }
    }
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

delegate_compositor!(State);
delegate_xdg_shell!(State);
delegate_shm!(State);
delegate_seat!(State);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_keeps_only_what_is_inside_the_picture() {
        assert_eq!(clip((90, 40, 20, 20), (100, 50)), Some((90, 40, 10, 10)));
        assert_eq!(clip((100, 0, 5, 5), (100, 50)), None);
    }

    #[test]
    fn damage_beyond_the_surface_does_not_overflow() {
        assert_eq!(
            damaged_area(0, 0, i32::MAX, i32::MAX),
            (0, 0, i32::MAX as u32, i32::MAX as u32)
        );
        assert_eq!(damaged_area(-5, -5, 10, 3), (0, 0, 5, 0));
    }
}
