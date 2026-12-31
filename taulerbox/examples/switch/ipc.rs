//! taulerbox's own IPC socket. It speaks Sway's protocol, so `swaymsg -s` and anything else
//! written for Sway sees every machine's workspaces as one list.
//!
//! Only running commands, listing workspaces and following workspace changes are answered.
//! Everything else gets an error, since a client that hears nothing would wait forever.
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc;
use std::thread;

const MAGIC: &[u8; 6] = b"i3-ipc";
/// Far above any real command, and low enough that a bad length cannot exhaust memory.
const MAX_PAYLOAD: usize = 1 << 20;
const RUN_COMMAND: u32 = 0;
const GET_WORKSPACES: u32 = 1;
const SUBSCRIBE: u32 = 2;
const WORKSPACE_EVENT: u32 = 0x8000_0000;

pub enum Request {
    Run(String),
    Workspaces,
    Subscribe,
}

/// Sends messages back to one client. Clones all reach the same client.
#[derive(Clone)]
pub struct Client {
    kind: u32,
    messages: mpsc::Sender<Vec<u8>>,
}

impl Client {
    /// Answers the request this came with. `false` once the client has gone.
    pub fn reply(&self, body: &serde_json::Value) -> bool {
        self.messages.send(encode(self.kind, body)).is_ok()
    }

    /// Tells a subscribed client that the merged list changed. `false` once it has gone.
    pub fn workspaces_changed(&self) -> bool {
        let body = serde_json::json!({"change": "focus", "current": null, "old": null});
        self.messages.send(encode(WORKSPACE_EVENT, &body)).is_ok()
    }
}

pub fn serve(listener: UnixListener, handle: impl Fn(Request, Client) + Clone + Send + 'static) {
    thread::spawn(move || {
        for stream in listener.incoming() {
            let handle = handle.clone();
            match stream {
                Ok(stream) => drop(thread::spawn(move || serve_client(stream, handle))),
                Err(e) => return tracing::warn!("taulerbox's IPC socket stopped: {e}"),
            }
        }
    });
}

fn serve_client(mut stream: UnixStream, handle: impl Fn(Request, Client)) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let (messages, queue) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        for message in queue {
            if writer.write_all(&message).is_err() {
                break;
            }
        }
    });
    while let Ok((kind, payload)) = read_message(&mut stream) {
        let client = Client {
            kind,
            messages: messages.clone(),
        };
        match kind {
            RUN_COMMAND => handle(Request::Run(payload), client),
            GET_WORKSPACES => handle(Request::Workspaces, client),
            SUBSCRIBE => handle(Request::Subscribe, client),
            _ => {
                client.reply(&serde_json::json!(
                    {"success": false, "error": "taulerbox does not answer this request"}
                ));
            }
        }
    }
}

fn read_message(stream: &mut impl Read) -> std::io::Result<(u32, String)> {
    let mut header = [0; 14];
    stream.read_exact(&mut header)?;
    let number = |at: usize| u32::from_ne_bytes([0, 1, 2, 3].map(|i| header[at + i]));
    let len = number(6) as usize;
    if &header[..6] != MAGIC || len > MAX_PAYLOAD {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut payload = vec![0; len];
    stream.read_exact(&mut payload)?;
    Ok((number(10), String::from_utf8_lossy(&payload).into_owned()))
}

fn encode(kind: u32, body: &serde_json::Value) -> Vec<u8> {
    let body = body.to_string();
    let mut message = MAGIC.to_vec();
    message.extend((body.len() as u32).to_ne_bytes());
    message.extend(kind.to_ne_bytes());
    message.extend(body.as_bytes());
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_reads_back_as_it_was_written() {
        let message = encode(RUN_COMMAND, &serde_json::json!(["é"]));
        let (kind, payload) = read_message(&mut message.as_slice()).unwrap();
        assert_eq!((kind, payload.as_str()), (RUN_COMMAND, r#"["é"]"#));
    }

    #[test]
    fn an_oversized_length_is_refused_before_it_is_read() {
        let mut message = encode(RUN_COMMAND, &serde_json::json!([]));
        message[6..10].copy_from_slice(&u32::MAX.to_ne_bytes());
        assert!(read_message(&mut message.as_slice()).is_err());
    }
}
