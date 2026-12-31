//! What a presenter thread sleeps on: its commands and its display, at once.
//!
//! A channel cannot be waited on together with a socket, so the command sender also
//! pings an eventfd, and the presenter's poll(2) waits on that and the display's
//! socket (ADR 0042). Pings add up in the eventfd until the next wait reads them, so
//! a burst costs one wakeup and one sent while the presenter is busy is not lost.

use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;

use rustix::event::{eventfd, poll, EventfdFlags, PollFd, PollFlags};
use rustix::io::{read, retry_on_intr, write};

#[derive(Clone)]
pub struct Ping(Arc<OwnedFd>);

impl Ping {
    pub fn new() -> std::io::Result<Self> {
        let fd = eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC)?;
        Ok(Ping(Arc::new(fd)))
    }

    /// Ends the current or the next [`wait`](Self::wait).
    pub fn ping(&self) {
        // Fails only when the counter is full, and then a ping is already pending.
        let _ = write(&*self.0, &1u64.to_ne_bytes());
    }

    /// Sleeps until a ping arrives or `display` is ready for `interest`.
    ///
    /// The pings are cleared here, so a caller that drains its commands after this
    /// returns misses none: a later command comes with a later ping.
    pub fn wait(&self, display: impl AsFd, interest: PollFlags) -> std::io::Result<()> {
        let mut fds = [
            PollFd::new(&display, interest),
            PollFd::new(&*self.0, PollFlags::IN),
        ];
        retry_on_intr(|| poll(&mut fds, None))?;
        let _ = read(&*self.0, &mut [0u8; 8]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flood of commands must cost the presenter one wakeup, not one each.
    #[test]
    fn a_burst_of_pings_ends_only_one_wait() {
        let (display, _compositor) = std::io::pipe().unwrap();
        let ping = Ping::new().unwrap();
        for _ in 0..1000 {
            ping.ping();
        }
        ping.wait(&display, PollFlags::IN).unwrap();

        let mut left = [PollFd::new(&*ping.0, PollFlags::IN)];
        let ready = poll(&mut left, Some(&Default::default())).unwrap();
        assert_eq!(ready, 0, "the burst would end a second wait too");
    }
}
