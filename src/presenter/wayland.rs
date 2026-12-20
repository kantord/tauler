use std::sync::mpsc;

use super::drain_commands;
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
    event_tx: PresenterEvents,
) {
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
                                });
                            }
                        }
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
                                let press = PointerEvent {
                                    panel_id: id.clone(),
                                    x,
                                    y,
                                    phys_width,
                                    phys_height,
                                    dpr: panel.dpr,
                                    phase: PointerPhase::Press,
                                    buttons: dom_button(&button),
                                    trace: tauler::trace::Trace::begin(),
                                };
                                let release = PointerEvent {
                                    phase: PointerPhase::Release,
                                    buttons: 0,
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
    }
}

/// Which button this is, as a DOM `buttons` bit: 1 primary, 2 secondary, 4 auxiliary.
///
/// The same numbering the X11 and macOS presenters produce, so a handler sees one
/// vocabulary whatever it is running on (`docs/adr/0020`). The windowing layer reports
/// presses only, not releases, so the mask carries just the button pressed.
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
    use super::{dom_button, scale_click_to_physical};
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
