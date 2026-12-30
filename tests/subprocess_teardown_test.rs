//! End-to-end check that a signal ending tauler also ends its Subprocesses.

#![cfg(not(target_os = "macos"))]

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use rstest::rstest;
use tempfile::TempDir;
use x11rb::rust_connection::RustConnection;

const PID_FILE: &str = "subprocess.pid";
const GRANDCHILD_PID_FILE: &str = "grandchild.pid";
const LOG_FILE: &str = "tauler.log";
const SLEEPS: &str = r#"echo $$ > "$HOME/subprocess.pid"; sleep 300"#;
const SLEEPS_IGNORING_SIGTERM: &str =
    r#"trap '' TERM; echo $$ > "$HOME/subprocess.pid"; while :; do sleep 0.2; done"#;
/// The layout's render never returns once it reads this script's line.
const FREEZES_TAULER: &str = r#"sleep 300 & echo $! > "$HOME/grandchild.pid"; echo $$ > "$HOME/subprocess.pid"; echo freeze; wait"#;

struct Xvfb {
    child: Child,
    display: String,
}

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Start Xvfb on a free display at or above `base`, or `None` if it is not
/// installed. Tests run in parallel, so each passes its own base.
fn start_xvfb(base: u32) -> Option<Xvfb> {
    for n in base..base + 5 {
        let display = format!(":{n}");
        let child = Command::new("Xvfb")
            .args([&display, "-screen", "0", "1280x1024x24"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut server = Xvfb { child, display };
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(50));
            if matches!(server.child.try_wait(), Ok(Some(_))) {
                break; // display already taken; that server is not ours
            }
            if RustConnection::connect(Some(&server.display)).is_ok() {
                return Some(server);
            }
        }
    }
    None
}

fn poll<T>(timeout: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = probe() {
            return Some(value);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn read_pid(home: &Path, file: &str) -> Option<i32> {
    let text = std::fs::read_to_string(home.join(file)).ok()?;
    text.trim().parse().ok()
}

fn is_alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

struct Tauler {
    child: Child,
    home: TempDir,
    _xvfb: Xvfb,
}

impl Drop for Tauler {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(pid) = read_pid(self.home.path(), PID_FILE) {
            // A Subprocess leads its own process group, so this gets its `sleep` too,
            // even when the shell itself is already dead.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
    }
}

impl Tauler {
    /// Run tauler with one Subprocess running `script`, and return both once the
    /// Subprocess is up. `None` if Xvfb is not installed.
    fn start(display_base: u32, script: &str, sighup: libc::sighandler_t) -> Option<(Tauler, i32)> {
        let xvfb = start_xvfb(display_base)?;
        let home = tempfile::tempdir().unwrap();
        let config_dir = home.path().join(".config/tauler");
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::create_dir_all(home.path().join(".local/share")).unwrap();
        let layout = r#"---
---
export default function render() {
  const v = useStringStream("sh", `SCRIPT`);
  if (v === "freeze") {
    warn("render is frozen");
    while (true) {}
  }
  return (
    <root>
      <panel id="bar" anchor="top" width={ctx.screen_width} height={32}>
        <div class="w-full h-full bg-black text-white">{v ?? "waiting"}</div>
      </panel>
    </root>
  );
}
"#;
        std::fs::write(
            config_dir.join("layout.op.mdx"),
            layout.replace("SCRIPT", script),
        )
        .unwrap();

        let log = home.path().join(LOG_FILE);
        let mut command = Command::new(env!("CARGO_BIN_EXE_tauler"));
        command
            .env("HOME", home.path())
            .env("DISPLAY", &xvfb.display)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("TAULER_BACKEND")
            .env_remove("RUST_LOG")
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&log).unwrap());
        // Set explicitly: the test runner may itself ignore these, and that is inherited.
        unsafe {
            command.pre_exec(move || {
                libc::signal(libc::SIGINT, libc::SIG_DFL);
                libc::signal(libc::SIGHUP, sighup);
                Ok(())
            });
        }
        let tauler = Tauler {
            child: command.spawn().unwrap(),
            home,
            _xvfb: xvfb,
        };
        let subprocess = poll(Duration::from_secs(20), || {
            read_pid(tauler.home.path(), PID_FILE)
        })
        .unwrap_or_else(|| {
            let log = std::fs::read_to_string(&log).unwrap_or_default();
            panic!("the Subprocess never started; tauler's log:\n{log}")
        });
        Some((tauler, subprocess))
    }

    fn signal(&self, signal: i32) {
        let sent = unsafe { libc::kill(self.child.id() as i32, signal) };
        assert_eq!(sent, 0, "tauler must still be there to signal");
    }

    fn wait(&mut self, timeout: Duration) -> Option<ExitStatus> {
        poll(timeout, || self.child.try_wait().unwrap())
    }
}

fn assert_gone(subprocess: i32) {
    // Generous: a dead orphan still answers `kill(pid, 0)` until init reaps it.
    let gone = poll(Duration::from_secs(5), || {
        (!is_alive(subprocess)).then_some(())
    });
    assert!(gone.is_some(), "the Subprocess was left alive");
}

#[rstest]
#[case::sigterm(libc::SIGTERM, 110)]
#[case::sigint(libc::SIGINT, 115)]
#[case::sighup(libc::SIGHUP, 120)]
#[case::sigkill(libc::SIGKILL, 135)]
fn a_signal_ends_tauler_and_its_subprocess(#[case] signal: i32, #[case] display_base: u32) {
    let Some((mut tauler, subprocess)) = Tauler::start(display_base, SLEEPS, libc::SIG_DFL) else {
        println!("SKIP: Xvfb not available");
        return;
    };

    tauler.signal(signal);

    let status = tauler
        .wait(Duration::from_secs(8))
        .expect("tauler must end after the signal");
    assert_eq!(
        status.signal(),
        Some(signal),
        "tauler must report being killed by the signal it was sent"
    );
    assert_gone(subprocess);
}

#[test]
fn an_ignored_sighup_leaves_tauler_and_its_subprocess_running() {
    let Some((mut tauler, subprocess)) = Tauler::start(125, SLEEPS, libc::SIG_IGN) else {
        println!("SKIP: Xvfb not available");
        return;
    };

    tauler.signal(libc::SIGHUP);

    assert_eq!(
        tauler.wait(Duration::from_secs(2)),
        None,
        "tauler must keep running under nohup"
    );
    assert!(is_alive(subprocess), "the Subprocess must keep running");
}

#[test]
fn a_second_sigterm_ends_tauler_without_waiting_for_its_subprocess() {
    let Some((mut tauler, _)) = Tauler::start(130, SLEEPS_IGNORING_SIGTERM, libc::SIG_DFL) else {
        println!("SKIP: Xvfb not available");
        return;
    };

    tauler.signal(libc::SIGTERM);
    std::thread::sleep(Duration::from_millis(300));
    tauler.signal(libc::SIGTERM);

    tauler
        .wait(Duration::from_secs(5))
        .expect("a second SIGTERM must end tauler without waiting for the Subprocess");
}

#[test]
fn a_second_sigterm_ends_a_frozen_tauler_and_what_its_subprocess_started() {
    let Some((mut tauler, _)) = Tauler::start(140, FREEZES_TAULER, libc::SIG_DFL) else {
        println!("SKIP: Xvfb not available");
        return;
    };
    let home = tauler.home.path();
    let grandchild = read_pid(home, GRANDCHILD_PID_FILE).unwrap();
    poll(Duration::from_secs(20), || {
        let log = std::fs::read_to_string(home.join(LOG_FILE)).ok()?;
        log.contains("render is frozen").then_some(())
    })
    .expect("the layout must freeze tauler");

    tauler.signal(libc::SIGTERM);
    assert_eq!(
        tauler.wait(Duration::from_secs(2)),
        None,
        "a frozen tauler can't act on the first SIGTERM"
    );
    assert!(is_alive(grandchild), "the grandchild must still be running");
    tauler.signal(libc::SIGTERM);

    let status = tauler
        .wait(Duration::from_secs(5))
        .expect("a second SIGTERM must end a frozen tauler");
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    assert_gone(grandchild);
}
