use std::sync::mpsc;

use super::drain_commands;
use tauler::ping::Ping;
use tauler::presentation::{
    PointerEvent, PointerPhase, PresentationThread, PresenterEvent, PresenterEvents, SurfaceCommand,
};
use tauler::windowing::wayland::WaylandDisplayServer;
use tauler::windowing::{DisplayServer, MouseButton, WindowEvent};

fn apply_wayland_cmd(pt: &mut PresentationThread<WaylandDisplayServer>, cmd: SurfaceCommand) {
    let PresentationThread {
        ref mut dm,
        ref mut presenter,
    } = pt;
    if let Err(e) = presenter.apply(cmd, dm) {
        tracing::error!(error = %e, "wayland presenter apply failed");
    }
}

pub(crate) fn run_wayland_presenter_thread(
    mut pt: PresentationThread<WaylandDisplayServer>,
    command_rx: mpsc::Receiver<SurfaceCommand>,
    ping: Ping,
    event_tx: PresenterEvents,
) {
    let mut held = HeldButtons::default();
    loop {
        if drain_commands(&command_rx, |cmd| apply_wayland_cmd(&mut pt, cmd)) {
            return;
        }
        pt.dm.flush();

        for (surface_id, new_size) in pt.dm.take_pending_configures() {
            for panel in pt.presenter.panels.values_mut() {
                if panel.surface_id != surface_id {
                    continue;
                }
                panel.configure(new_size);
                let _ = event_tx.send(PresenterEvent::NeedsRender);
            }
        }

        match pt.dm.dispatch() {
            Ok(events) => {
                for event in events {
                    match event {
                        WindowEvent::OutputsChanged => {
                            if let Some(report) = pt.dm.output_report() {
                                let _ = event_tx.send(PresenterEvent::OutputsChanged {
                                    outputs: report.outputs,
                                    primary_name: report.primary_name,
                                    // The compositor-reported scale of the primary output
                                    // (not a separate Xft.dpi-style value — that split is
                                    // X11-only) is already the number layout math should use.
                                    context_dpr: report.context_dpr,
                                    context_dpi: 96.0,
                                });
                            }
                        }
                        WindowEvent::Release { button } => held.release(&button),
                        WindowEvent::PointerLeft => held.clear(),
                        WindowEvent::Click {
                            panel_id,
                            x_logical,
                            y_logical,
                            button,
                        } => {
                            if let Some((id, panel)) = pt
                                .presenter
                                .panels
                                .iter()
                                .find(|(_, p)| p.surface_id.to_string() == panel_id)
                            {
                                let (x, y, phys_width, phys_height) = scale_click_to_physical(
                                    x_logical,
                                    y_logical,
                                    panel.width,
                                    panel.height,
                                    panel.dpr,
                                );
                                // Wayland reports no motion here, so a click is a
                                // press immediately followed by a release. Sending
                                // both matters: a press alone would start a capture
                                // that nothing ever ends (`docs/adr/0020`).
                                let (pressed, released) = held.press(&button);
                                let press = PointerEvent {
                                    panel_id: id.clone(),
                                    x,
                                    y,
                                    phys_width,
                                    phys_height,
                                    dpr: panel.dpr,
                                    phase: PointerPhase::Press,
                                    buttons: pressed,
                                    trace: tauler::trace::Trace::begin(),
                                };
                                let release = PointerEvent {
                                    phase: PointerPhase::Release,
                                    buttons: released,
                                    ..press.clone()
                                };
                                let _ = event_tx.send(PresenterEvent::Pointer(press));
                                let _ = event_tx.send(PresenterEvent::Pointer(release));
                            }
                        }
                    }
                }
            }
            Err(_) => {
                tracing::info!("Wayland compositor disconnected, exiting");
                return;
            }
        }

        if let Err(e) = pt.dm.wait(&ping) {
            tracing::error!(error = %e, "waiting for Wayland events failed, presenter exiting");
            return;
        }
    }
}

/// The buttons down right now, as a DOM `buttons` mask.
///
/// A click is sent as a press and an immediate release, but the button itself stays
/// down until the compositor says it came up. So the mask a press reports includes
/// every button already held, and the synthesized release reports those others,
/// as on X11.
#[derive(Default)]
struct HeldButtons(u16);

impl HeldButtons {
    /// The masks for a press of `button` and for the release sent right after it.
    fn press(&mut self, button: &MouseButton) -> (u16, u16) {
        let others = self.0;
        self.0 |= dom_button(button);
        (self.0, others)
    }

    fn release(&mut self, button: &MouseButton) {
        self.0 &= !dom_button(button);
    }

    /// Forget every held button: the pointer left the panel, so their releases
    /// will not be reported.
    fn clear(&mut self) {
        self.0 = 0;
    }
}

/// Which button this is, as a DOM `buttons` bit: 1 primary, 2 secondary, 4 auxiliary.
///
/// The same numbering the X11 and macOS presenters produce, so a handler sees one
/// vocabulary whatever it is running on (`docs/adr/0020`).
fn dom_button(button: &MouseButton) -> u16 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
        MouseButton::Other(_) => 0,
    }
}

fn scale_click_to_physical(
    x_logical: f32,
    y_logical: f32,
    logical_width: u32,
    logical_height: u32,
    dpr: f32,
) -> (f32, f32, u32, u32) {
    (
        x_logical * dpr,
        y_logical * dpr,
        (logical_width as f32 * dpr).round() as u32,
        (logical_height as f32 * dpr).round() as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::{dom_button, scale_click_to_physical, HeldButtons};
    use tauler::windowing::MouseButton;

    /// A right or middle click must not reach the layout as a primary click
    /// (issue #978). Same numbering as the X11 and macOS presenters.
    #[test]
    fn each_button_maps_to_its_dom_bit() {
        assert_eq!(dom_button(&MouseButton::Left), 1, "primary");
        assert_eq!(dom_button(&MouseButton::Right), 2, "secondary");
        assert_eq!(dom_button(&MouseButton::Middle), 4, "auxiliary");
        assert_eq!(dom_button(&MouseButton::Other(0x113)), 0, "side button");
    }

    /// A press reports every button down at that moment, the X11 way: holding the
    /// primary and pressing the secondary gives 3, not 2.
    #[test]
    fn a_press_while_another_button_is_held_reports_both() {
        let mut held = HeldButtons::default();
        assert_eq!(
            held.press(&MouseButton::Left),
            (1, 0),
            "press, then its release"
        );
        assert_eq!(
            held.press(&MouseButton::Right),
            (1 | 2, 1),
            "left still held"
        );
    }

    /// Once a button really comes up it is no longer reported as held.
    #[test]
    fn a_released_button_is_no_longer_held() {
        let mut held = HeldButtons::default();
        held.press(&MouseButton::Left);
        held.release(&MouseButton::Left);
        assert_eq!(held.press(&MouseButton::Right), (2, 0));
    }

    /// A release the panel never sees (the pointer left first) must not leave a
    /// button stuck down forever.
    #[test]
    fn leaving_the_panel_forgets_every_held_button() {
        let mut held = HeldButtons::default();
        held.press(&MouseButton::Left);
        held.press(&MouseButton::Middle);
        held.clear();
        assert_eq!(held.press(&MouseButton::Right), (2, 0));
    }

    #[test]
    fn scale_click_to_physical_at_dpr_1_is_identity() {
        let result = scale_click_to_physical(50.0, 20.0, 200, 30, 1.0);
        assert_eq!(result, (50.0, 20.0, 200, 30));
    }

    #[test]
    fn scale_click_to_physical_at_dpr_2_doubles_all() {
        let result = scale_click_to_physical(50.0, 20.0, 200, 30, 2.0);
        assert_eq!(result, (100.0, 40.0, 400, 60));
    }

    #[test]
    fn scale_click_to_physical_fractional_dpr_rounds_dims() {
        let result = scale_click_to_physical(40.0, 10.0, 100, 30, 1.5);
        assert_eq!(result, (60.0, 15.0, 150, 45));
    }
}
