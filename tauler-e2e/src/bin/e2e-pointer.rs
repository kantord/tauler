//! Press one mouse button at one point of a headless Sway screen.
//!
//! `e2e-pointer <x> <y> <screen-width> <screen-height> <left|right|middle>`
//!
//! The Sway image has no input devices (`WLR_LIBINPUT_NO_DEVICES`), so its seat
//! has no pointer and `swaymsg seat … cursor press` reaches no client. This
//! creates a pointer through `wlr-virtual-pointer`, moves it to the point and
//! clicks, so a client sees real `wl_pointer` events. It runs inside the
//! container, where `WAYLAND_DISPLAY` names Sway's socket.
//!
//! The pauses are there because a new device is not usable at once: the seat
//! gains the pointer capability, and the client under test has to bind a
//! `wl_pointer` before any button event can reach it.

use std::time::Duration;

use wayland_client::protocol::{wl_pointer::ButtonState, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

/// Linux input event codes, from `linux/input-event-codes.h`.
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

#[derive(Default)]
struct Globals {
    seat: Option<wl_seat::WlSeat>,
    manager: Option<ZwlrVirtualPointerManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Globals {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name, interface, ..
        } = event
        else {
            return;
        };
        match interface.as_str() {
            "wl_seat" => state.seat = Some(registry.bind(name, 1, qh, ())),
            "zwlr_virtual_pointer_manager_v1" => {
                state.manager = Some(registry.bind(name, 1, qh, ()))
            }
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(Globals: ignore wl_seat::WlSeat);
wayland_client::delegate_noop!(Globals: ZwlrVirtualPointerManagerV1);
wayland_client::delegate_noop!(Globals: ZwlrVirtualPointerV1);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [x, y, width, height, button] = args.as_slice() else {
        return Err(
            "usage: e2e-pointer <x> <y> <screen-width> <screen-height> <left|right|middle>".into(),
        );
    };
    let (x, y, width, height): (u32, u32, u32, u32) =
        (x.parse()?, y.parse()?, width.parse()?, height.parse()?);
    let code = match button.as_str() {
        "left" => BTN_LEFT,
        "right" => BTN_RIGHT,
        "middle" => BTN_MIDDLE,
        other => return Err(format!("unknown button {other:?}").into()),
    };

    let conn = Connection::connect_to_env()?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut globals = Globals::default();
    queue.roundtrip(&mut globals)?;
    let seat = globals.seat.as_ref().ok_or("compositor has no wl_seat")?;
    let manager = globals
        .manager
        .as_ref()
        .ok_or("compositor does not offer zwlr_virtual_pointer_manager_v1")?;

    let pointer = manager.create_virtual_pointer(Some(seat), &qh, ());
    let settle = |queue: &mut wayland_client::EventQueue<Globals>, globals: &mut Globals| {
        queue.roundtrip(globals)?;
        std::thread::sleep(Duration::from_millis(300));
        Ok::<_, wayland_client::DispatchError>(())
    };
    settle(&mut queue, &mut globals)?;

    pointer.motion_absolute(0, x, y, width, height);
    pointer.frame();
    settle(&mut queue, &mut globals)?;

    pointer.button(1, code, ButtonState::Pressed);
    pointer.frame();
    pointer.button(2, code, ButtonState::Released);
    pointer.frame();
    settle(&mut queue, &mut globals)?;

    pointer.destroy();
    queue.roundtrip(&mut globals)?;
    Ok(())
}
