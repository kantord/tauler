//! Stops layout code that never finishes. A handler or a render runs on the main loop,
//! so an endless loop in one would freeze every panel, and the reload that brings the fix.
//!
//! One interrupt handler is installed per QuickJS runtime, when the runtime is built, and
//! reads a deadline that [`TimeLimit::run`] sets and clears. Installing one per call is
//! not possible where the calls are made: it takes the runtime lock, which
//! `Context::with` already holds.
//!
//! DECISION: the clock is the processor time this thread used, not the time on the wall.
//! Reason: an endless loop always uses the processor, and nothing else that makes a call
//! take long is the layout's fault: a wait for a subprocess (the reconciler runtime has
//! `sh`), or a machine too busy to run tauler. Rejected: a wall-clock deadline, which
//! would stop both of those.
//!
//! QuickJS asks the handler at function calls and loop turns, so a call into native code
//! is never cut short. A stop cannot be caught by the layout, and it skips the layout's
//! `finally` blocks too: whatever JavaScript has to be put right afterwards is put right
//! by the caller, once [`TimeLimit::run`] has returned and nothing is limited any more.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How long one handler may run. It exists to stop runaway code: a handler normally takes
/// microseconds, and a quarter of a second is already a visible stall.
pub(crate) const HANDLER_LIMIT: Duration = Duration::from_millis(250);

/// How long the layout file may run: its modules while they load, or one render. It exists
/// to stop runaway code, not slow layouts: a render takes about a millisecond, and one of
/// 10,000 rows takes 0.3 s in a debug build.
pub(crate) const LAYOUT_LIMIT: Duration = Duration::from_secs(2);

/// The deadline while nothing is limited.
const NONE: u64 = u64::MAX;

/// The time limit of one runtime. A runtime runs one call at a time, on one thread.
pub(crate) struct TimeLimit(Arc<Shared>);

struct Shared {
    /// In nanoseconds of [`thread_cpu_time`].
    deadline: AtomicU64,
    /// Whether the last limited call was stopped.
    stopped: AtomicBool,
}

impl TimeLimit {
    /// Limits `runtime`. Outside `Context::with`: this takes the runtime lock.
    pub(crate) fn install(runtime: &rquickjs::Runtime) -> Self {
        let shared = Arc::new(Shared {
            deadline: AtomicU64::new(NONE),
            stopped: AtomicBool::new(false),
        });
        let read = Arc::clone(&shared);
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let deadline = read.deadline.load(Ordering::Relaxed);
            let stop = deadline != NONE && thread_cpu_time() > deadline;
            if stop {
                read.stopped.store(true, Ordering::Relaxed);
            }
            stop
        })));
        Self(shared)
    }

    /// Runs `f`, and stops the JavaScript it calls after `limit`. A stopped call is an
    /// error whatever `f` returned (an `async` function swallows the stop). The error
    /// names `what` ran too long, and where it was.
    pub(crate) fn run<'js, T>(
        &self,
        ctx: &rquickjs::Ctx<'js>,
        limit: Duration,
        what: &str,
        f: impl FnOnce() -> rquickjs::Result<T>,
    ) -> rquickjs::Result<T> {
        self.0.stopped.store(false, Ordering::Relaxed);
        let deadline = thread_cpu_time() + limit.as_nanos() as u64;
        self.0.deadline.store(deadline, Ordering::Relaxed);
        let result = f();
        self.0.deadline.store(NONE, Ordering::Relaxed);
        if !self.stopped() {
            return result;
        }
        let stack = match result {
            Err(rquickjs::Error::Exception) => ctx
                .catch()
                .into_exception()
                .and_then(|interrupted| interrupted.stack()),
            _ => None,
        };
        let mut message = format!("{what} ran longer than {limit:?} and was stopped");
        if let Some(stack) = stack {
            message.push('\n');
            message.push_str(stack.trim_end());
        }
        Err(rquickjs::Exception::throw_message(ctx, &message))
    }

    /// Whether the last [`Self::run`] was stopped.
    pub(crate) fn stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Relaxed)
    }
}

/// The processor time the calling thread has used, in nanoseconds.
fn thread_cpu_time() -> u64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid timespec to write to. The clock exists on every Linux and
    // macOS tauler runs on; were it missing, the time would stay 0 and limit nothing.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}
