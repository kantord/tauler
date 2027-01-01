//! Counts how often a thread wakes up, for the tests that hold ADR 0042's rule that
//! an idle thread sleeps. Both crate roots declare this module, because the presenter
//! lives in the binary and the other threads in the library.

use std::time::Duration;

pub(crate) fn current_tid() -> i32 {
    unsafe { libc::gettid() }
}

/// How many times the threads `tids` of this process went to sleep during `window`.
/// A thread that sleeps right through it counts zero.
pub(crate) fn sleeps_during(window: Duration, tids: &[i32]) -> u64 {
    let total = || tids.iter().map(|tid| voluntary_switches(*tid)).sum::<u64>();
    let before = total();
    std::thread::sleep(window);
    total() - before
}

/// Panics if the thread has exited: a dead thread would otherwise pass as idle.
fn voluntary_switches(tid: i32) -> u64 {
    std::fs::read_to_string(format!("/proc/self/task/{tid}/status"))
        .expect("the thread should still be running")
        .lines()
        .find_map(|l| l.strip_prefix("voluntary_ctxt_switches:"))
        .and_then(|n| n.trim().parse().ok())
        .expect("the kernel reports voluntary context switches")
}
