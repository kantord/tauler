//! Talking to the Sway inside one machine, over its own IPC socket.
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc;
use std::thread;

use swayipc::{Connection, EventType};
use taulerbox::workspaces::Workspace;

pub enum FromSway {
    Workspaces(Vec<Workspace>),
    /// The answer to the oldest unanswered command.
    Ran(Result<(), String>),
    Gone,
}

/// Dropping this ends the thread that sends commands.
pub struct Sway {
    commands: mpsc::Sender<String>,
}

impl Sway {
    /// Connects, and reports through `report` until either side goes away. Commands and
    /// events have a connection each, because Sway answers in order on one and a slow
    /// command would hold up the workspace list.
    pub fn connect(
        socket: &Path,
        report: impl Fn(FromSway) + Clone + Send + 'static,
    ) -> anyhow::Result<Self> {
        let open = || UnixStream::connect(socket).map(Connection::from);
        let (mut runner, mut lister, watcher) = (open()?, open()?, open()?);
        // Through a forwarded socket, connecting succeeds even with nobody at the far end.
        // Only an answer proves that Sway is there.
        let first = list(&mut lister)?;

        let events = watcher.subscribe([EventType::Workspace])?;
        let watch = report.clone();
        thread::spawn(move || {
            watch(FromSway::Workspaces(first));
            for event in events {
                match event.and_then(|_| list(&mut lister)) {
                    Ok(workspaces) => watch(FromSway::Workspaces(workspaces)),
                    Err(e) => {
                        tracing::warn!("lost a machine's Sway: {e}");
                        break;
                    }
                }
            }
            watch(FromSway::Gone);
        });

        let (commands, queue) = mpsc::channel::<String>();
        thread::spawn(move || {
            for command in queue {
                let outcome = runner
                    .run_command(&command)
                    .and_then(|results| results.into_iter().collect::<Result<(), _>>());
                report(FromSway::Ran(outcome.map_err(|e| e.to_string())));
            }
        });
        Ok(Self { commands })
    }

    pub fn run(&self, command: String) {
        // The thread only ends when this sender does.
        let _ = self.commands.send(command);
    }
}

fn list(connection: &mut Connection) -> swayipc::Fallible<Vec<Workspace>> {
    let workspaces = connection.get_workspaces()?;
    Ok(workspaces
        .into_iter()
        .map(|w| Workspace {
            num: w.num,
            name: w.name,
            focused: w.focused,
            urgent: w.urgent,
        })
        .collect())
}
