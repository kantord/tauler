use std::sync::mpsc;
use tauler::presentation::SurfaceCommand;

#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(target_os = "linux")]
pub(crate) mod wayland;
#[cfg(not(target_os = "macos"))]
pub(crate) mod x11;

/// Applies every command already sent, without blocking.
/// Returns `true` when the thread should stop (Shutdown received or sender dropped).
pub(crate) fn drain_commands(
    command_rx: &mpsc::Receiver<SurfaceCommand>,
    mut apply: impl FnMut(SurfaceCommand),
) -> bool {
    loop {
        match command_rx.try_recv() {
            Ok(SurfaceCommand::Shutdown) | Err(mpsc::TryRecvError::Disconnected) => return true,
            Ok(cmd) => apply(cmd),
            Err(mpsc::TryRecvError::Empty) => return false,
        }
    }
}
