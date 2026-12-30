//! Ending tauler on SIGTERM, SIGINT or SIGHUP without leaving Subprocesses behind.
//!
//! The first signal asks the data loop to stop, and `main` then shuts down and ends by
//! that signal. A second one asks the Subprocesses to stop and ends tauler at once, without
//! waiting for them, for when the loop is frozen or a Subprocess is slow to exit.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

/// The first signal that asked tauler to end, or 0.
pub struct Termination(Arc<AtomicI32>);

impl Termination {
    /// Start handling the signals. `stop` and `notifier` are the data loop's.
    pub fn install(stop: Arc<AtomicBool>, notifier: mpsc::SyncSender<()>) -> io::Result<Self> {
        let handled = [SIGTERM, SIGINT, SIGHUP]
            .into_iter()
            .filter(|&signal| !is_ignored(signal));
        let mut signals = Signals::new(handled)?;
        let received = Arc::new(AtomicI32::new(0));
        let termination = Self(Arc::clone(&received));

        thread::spawn(move || {
            let mut signals = signals.forever();
            let Some(first) = signals.next() else { return };
            // Recorded before `stop`, so `main` can't take this for a binary reload.
            received.store(first, Ordering::SeqCst);
            stop.store(true, Ordering::SeqCst);
            let _ = notifier.try_send(());

            if let Some(second) = signals.next() {
                // The kernel's parent-death signal reaches only a direct child, not what it
                // started.
                optative_process_pool::terminate_all();
                end_by(second);
            }
        });
        Ok(termination)
    }

    /// End tauler by the signal it received, so its exit status names that signal.
    /// Does nothing if there was none.
    pub fn end_if_signalled(&self) {
        let signal = self.0.load(Ordering::SeqCst);
        if signal != 0 {
            end_by(signal);
        }
    }
}

/// `nohup` starts a program with SIGHUP ignored, and handling it would undo that.
fn is_ignored(signal: libc::c_int) -> bool {
    let mut current: libc::sigaction = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::sigaction(signal, std::ptr::null(), &mut current) };
    result == 0 && current.sa_sigaction == libc::SIG_IGN
}

fn end_by(signal: libc::c_int) {
    if let Err(e) = signal_hook::low_level::emulate_default_handler(signal) {
        tracing::error!("could not end by signal {signal}: {e}");
        std::process::exit(128 + signal);
    }
}
