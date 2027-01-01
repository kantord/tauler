use std::io::{PipeReader, PipeWriter};
use std::sync::mpsc;
use std::thread::JoinHandle;

use crate::managed_set::Lifecycle;
use optative_derive::lifecycle_trace;

use super::StreamItem;

pub struct BuiltInState {
    pub handle: JoinHandle<()>,
    /// Never written to: closing it is what tells the thread to stop.
    pub stop: PipeWriter,
}

#[derive(Clone)]
pub struct BuiltInSource {
    pub key: String,
    /// Runs on its own thread, and returns once the other end of the pipe closes. A
    /// pipe, so that the thread can wait for it together with a socket.
    pub func: fn(mpsc::Sender<StreamItem>, String, PipeReader),
}

impl BuiltInSource {
    fn spawn(self, output: &mpsc::Sender<StreamItem>) -> std::io::Result<BuiltInState> {
        let (stopped, stop) = std::io::pipe()?;
        let output = output.clone();
        let handle = std::thread::spawn(move || (self.func)(output, self.key, stopped));
        Ok(BuiltInState { handle, stop })
    }
}

impl std::fmt::Display for BuiltInSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.key)
    }
}

#[lifecycle_trace]
impl Lifecycle for BuiltInSource {
    type Key = String;
    type State = BuiltInState;
    type Context = ();
    type Output = mpsc::Sender<StreamItem>;
    type Error = std::io::Error;

    fn key(&self) -> String {
        self.key.clone()
    }

    fn display_name(&self) -> String {
        self.key.clone()
    }

    fn enter(self, _ctx: &mut (), output: &mut Self::Output) -> Result<Self::State, Self::Error> {
        self.spawn(output)
    }

    fn reconcile_self(
        self,
        state: &mut Self::State,
        _ctx: &mut (),
        output: &mut Self::Output,
    ) -> Result<(), Self::Error> {
        if state.handle.is_finished() {
            *state = self.spawn(output)?;
        }
        Ok(())
    }

    fn exit(
        state: Self::State,
        _ctx: &mut (),
        _output: &mut Self::Output,
    ) -> Result<(), Self::Error> {
        drop(state.stop);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::data_loop::StreamKind;
    use std::io::Read;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Test helper: sends exactly one StreamItem then returns.
    fn send_one_item(tx: mpsc::Sender<StreamItem>, key: String, _stop: PipeReader) {
        let _ = tx.send(StreamItem {
            key: (key, None),
            stream: StreamKind::Stdout,
            line: "hello-from-builtin".to_string(),
        });
    }

    // Claim 1: `enter` spawns a thread; a function that sends one StreamItem then exits
    // should deliver that item to the receiver.
    #[test]
    fn enter_spawns_thread_and_delivers_item() {
        let (mut tx, rx) = mpsc::channel::<StreamItem>();
        let source = BuiltInSource {
            key: "test-source".to_string(),
            func: send_one_item,
        };

        let _state = source
            .enter(&mut (), &mut tx)
            .expect("enter must return Ok(state)");

        let item = rx
            .recv_timeout(Duration::from_millis(500))
            .expect("enter must spawn a thread that delivers a StreamItem");
        assert_eq!(
            item.key.0, "test-source",
            "StreamItem key must match the source key"
        );
        assert_eq!(
            item.line, "hello-from-builtin",
            "StreamItem line must match what the helper function sent"
        );
    }

    // Claim 2: `update` restarts a finished thread; after the thread from `enter` exits
    // naturally, calling `update` should spawn a fresh thread that delivers another item.
    #[test]
    fn update_restarts_finished_thread() {
        let (mut tx, rx) = mpsc::channel::<StreamItem>();
        let source = BuiltInSource {
            key: "restart-source".to_string(),
            func: send_one_item,
        };

        // enter: thread runs, sends item, then finishes
        let mut state = source
            .clone()
            .enter(&mut (), &mut tx)
            .expect("enter must succeed");

        // drain the first item
        let _ = rx
            .recv_timeout(Duration::from_millis(500))
            .expect("first item must arrive after enter");

        // wait for the thread to finish naturally
        std::thread::sleep(Duration::from_millis(100));

        // update: should detect finished thread and restart it
        source
            .reconcile_self(&mut state, &mut (), &mut tx)
            .expect("reconcile_self must return Ok");

        let item = rx
            .recv_timeout(Duration::from_millis(500))
            .expect("update must restart the thread and deliver a new StreamItem");
        assert_eq!(
            item.key.0, "restart-source",
            "restarted thread must use the source key"
        );
        assert_eq!(
            item.line, "hello-from-builtin",
            "restarted thread must deliver the expected line"
        );
    }

    /// Test helper: reports once the stop pipe has closed.
    fn wait_for_stop(tx: mpsc::Sender<StreamItem>, key: String, mut stop: PipeReader) {
        let _ = stop.read(&mut [0u8; 1]);
        send_one_item(tx, key, stop);
    }

    // Claim 3: `exit` closes the stop pipe, which a thread blocked on it notices.
    #[test]
    fn exit_closes_the_stop_pipe() {
        let (mut tx, rx) = mpsc::channel::<StreamItem>();
        let source = BuiltInSource {
            key: "exit-source".to_string(),
            func: wait_for_stop,
        };

        let state = source.enter(&mut (), &mut tx).expect("enter must succeed");
        assert!(
            rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "the stop pipe must stay open before exit"
        );

        let _ = BuiltInSource::exit(state, &mut (), &mut tx);

        rx.recv_timeout(Duration::from_secs(5))
            .expect("exit must close the stop pipe");
    }
}
