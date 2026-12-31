//! Several machines' Sway desktops in one window, as if they were one.
//!
//! A prototype, to find out whether switching between machines can feel like switching
//! between workspaces. Each `--machine NAME=DIR` names a directory holding two sockets:
//!
//! - `wayland.sock`, which taulerbox creates and the machine's Sway connects to
//!   ([`desktop`]);
//! - `sway.sock`, that Sway's own IPC socket, which taulerbox connects to ([`sway`]).
//!
//! Getting those two sockets in and out of the machine is somebody else's job, for example
//! `waypipe` and `ssh -L`. See `machine.sh` next to this file.
//!
//! ```sh
//! cargo run --release -p taulerbox --example switch -- \
//!     --machine work=/tmp/box/work --machine home=/tmp/box/home \
//!     --pin 5=home --socket /tmp/box/taulerbox.sock
//! taulerbox/examples/switch/machine.sh /tmp/box/work root@work
//! taulerbox/examples/switch/machine.sh /tmp/box/home root@home
//! ```
//!
//! `swaymsg -s /tmp/box/taulerbox.sock` then takes the usual commands, plus
//! `workspace --machine NAME WORKSPACE`. `RUST_LOG=switch=debug` times every switch.
//!
//! A workspace key is taken here before any machine sees it. The merged list
//! ([`taulerbox::workspaces`]) says which machine it belongs to, that machine's Sway is told
//! to switch, and the window shows that machine from then on.

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
mod ipc;
#[cfg(target_os = "linux")]
mod sway;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    app::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("this example only runs on Linux so far");
    std::process::exit(1);
}
