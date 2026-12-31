use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use tauler::data::data_loop::DataLoop;
#[cfg(not(target_os = "macos"))]
use tauler::data::data_loop::StreamItem;
use tauler::init_global_ctx;
#[cfg(target_os = "linux")]
use tauler::windowing::wayland::WaylandDisplayServer;
#[cfg(not(target_os = "macos"))]
use tauler::x11::outputs::resolve_primary_output_name;
#[cfg(not(target_os = "macos"))]
use tauler::x11::panel::{context_dpi_dpr, PanelContext};
#[cfg(not(target_os = "macos"))]
use x11rb::{connection::Connection, protocol::xproto::*, rust_connection::RustConnection};

mod app;
mod presenter;
mod termination;
#[cfg(all(test, target_os = "linux"))]
mod test_support;
#[cfg(not(target_os = "macos"))]
use app::{App, X11Init};
use app::{InterestingPaths, TickReceivers};
use termination::Termination;

const FREEZE_WATCHDOG_POLL_SECS: u64 = 10;
const FREEZE_STALE_THRESHOLD_SECS: u64 = 10;

/// `tauler pkg update` — the first CLI subcommand this codebase has had.
/// Dispatched before any window/App/logging setup: this is a short-lived,
/// one-shot operation, not the bar starting up. See `docs/adr/0041`.
fn run_pkg_subcommand(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    match args.get(2).map(String::as_str) {
        Some("update") => {
            let home = std::env::var("HOME").unwrap_or_default();
            let config_dir = std::path::PathBuf::from(&home).join(".config/tauler");
            let Some(layout_source) = tauler::layout_source::LayoutSource::detect(&config_dir)
            else {
                eprintln!(
                    "tauler pkg update: no layout file found (checked layout.op.mdx and layout.jsx)"
                );
                std::process::exit(1);
            };
            let lockfile_path = layout_source.dir().join("tauler-pkg.lock");
            let cache_root = std::path::PathBuf::from(&home).join(".cache/tauler/pkg");

            let summary = tauler::pkg::update::update_all(&lockfile_path, &cache_root)?;
            // Every pin change is printed, never silent — the security posture
            // ADR 0041 names: nothing re-pins without this explicit, user-invoked
            // command, and every change it makes is visible.
            for pkg in &summary.packages {
                match &pkg.outcome {
                    tauler::pkg::update::PackageOutcome::Updated { old, new } => {
                        println!("{}/{}: {old} -> {new}", pkg.owner, pkg.repo);
                    }
                    tauler::pkg::update::PackageOutcome::Unchanged => {
                        println!("{}/{}: unchanged", pkg.owner, pkg.repo);
                    }
                    tauler::pkg::update::PackageOutcome::Development => {
                        println!("{}/{}: skipped (development mode)", pkg.owner, pkg.repo);
                    }
                    tauler::pkg::update::PackageOutcome::Failed(e) => {
                        eprintln!("{}/{}: failed: {e}", pkg.owner, pkg.repo);
                    }
                }
            }
            if summary.reaped > 0 {
                println!(
                    "removed {} orphaned temp director{}",
                    summary.reaped,
                    if summary.reaped == 1 { "y" } else { "ies" }
                );
            }
            Ok(())
        }
        Some(other) => {
            eprintln!("tauler pkg: unknown subcommand '{other}' (expected 'update')");
            std::process::exit(1);
        }
        None => {
            eprintln!("tauler pkg: expected a subcommand (e.g. 'update')");
            std::process::exit(1);
        }
    }
}

fn detect_backend() -> &'static str {
    if cfg!(target_os = "macos") {
        return "macos";
    }
    if let Ok(b) = std::env::var("TAULER_BACKEND") {
        if b == "wayland" {
            return "wayland";
        }
        return "x11";
    }
    if std::env::var("WAYLAND_DISPLAY").is_ok() {
        "wayland"
    } else {
        "x11"
    }
}

fn init_logging() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
}

fn install_panic_hook(log_path: String) {
    std::panic::set_hook(Box::new(move |info| {
        let msg = format!("PANIC: {info}");
        tracing::error!("{msg}");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            use std::io::Write;
            let _ = writeln!(f, "{msg}");
        }
        // A release build aborts here, so nothing else would stop the subprocesses. Where
        // panics unwind, one on a side thread doesn't end tauler.
        if cfg!(panic = "abort") {
            optative_process_pool::terminate_all();
        }
    }));
}

fn spawn_freeze_watchdog(last_tick: Arc<std::sync::atomic::AtomicU64>, log_path: String) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(FREEZE_WATCHDOG_POLL_SECS));
        let last = last_tick.load(Ordering::Relaxed);
        if last == 0 {
            continue;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let stale = now.saturating_sub(last);
        if stale > FREEZE_STALE_THRESHOLD_SECS {
            let msg = format!("FREEZE: main loop stalled for {stale}s");
            tracing::error!("{msg}");
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
            {
                use std::io::Write;
                let _ = writeln!(f, "{msg}");
            }
        }
    });
}

/// Watches for both layout formats at once — `layout.op.mdx`, and the legacy
/// `layout.jsx` + `config.yaml` pair — regardless of which one is actually active. This
/// is what lets a config created after tauler booted with nothing configured still be
/// picked up (`App::handle_layout_reload` re-detects while nothing was found yet); it is
/// also just as correct for the common case where one of the three never appears at all.
fn setup_file_watchers(
    config_dir: &std::path::Path,
    exe_path: &std::path::Path,
    reload_tx: mpsc::Sender<()>,
    bin_reload_tx: mpsc::Sender<()>,
    dl_wake_tx: mpsc::SyncSender<()>,
) -> (
    std::sync::Arc<std::sync::Mutex<notify::RecommendedWatcher>>,
    InterestingPaths,
) {
    use notify::{EventKind, RecursiveMode, Watcher};

    // Canonicalized up front: FSEvents (macOS) reports real paths, so a path under a
    // symlinked ancestor (`/var`, or a config dir linked into a dotfiles checkout)
    // would never equal a reported one. `canonicalize` needs the path to exist, so
    // a not-yet-created directory keeps its original form (its watch is skipped below).
    let config_dir = config_dir
        .canonicalize()
        .unwrap_or_else(|_| config_dir.to_path_buf());
    // Only the exe's directory is resolved, not the exe itself: a replaced binary shows
    // up as an event on the name it was installed under, even if that name is a symlink.
    let exe_path = match (exe_path.parent(), exe_path.file_name()) {
        (Some(dir), Some(name)) => dir
            .canonicalize()
            .map_or_else(|_| exe_path.to_path_buf(), |d| d.join(name)),
        _ => exe_path.to_path_buf(),
    };
    let exe = exe_path.clone();
    let watched_layout_paths = [
        config_dir.join("layout.op.mdx"),
        config_dir.join("layout.jsx"),
        config_dir.join("config.yaml"),
    ];
    // Populated (and kept current) by `App`'s `WatchedPath` reconciliation as
    // imported `.jsx` files and the active theme file are discovered — see
    // `InterestingPaths`'s doc comment in `app.rs`.
    let interesting: InterestingPaths = Default::default();
    let interesting_for_callback = interesting.clone();

    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(event) = res else { return };
        match event.kind {
            EventKind::Modify(_) | EventKind::Create(_) => {}
            _ => return,
        }
        for path in &event.paths {
            if *path == exe {
                let _ = bin_reload_tx.send(());
                let _ = dl_wake_tx.try_send(());
            } else if watched_layout_paths.contains(path)
                || interesting_for_callback.lock().unwrap().contains(path)
            {
                let _ = reload_tx.send(());
                let _ = dl_wake_tx.try_send(());
            }
        }
    })
    .expect("failed to create file watcher");

    let watcher = std::sync::Arc::new(std::sync::Mutex::new(watcher));

    {
        let mut w = watcher.lock().unwrap();
        let dirs: std::collections::HashSet<&std::path::Path> =
            [Some(config_dir.as_path()), exe_path.parent()]
                .into_iter()
                .flatten()
                .collect();
        for dir in dirs {
            if dir.exists() {
                let _ = w.watch(dir, RecursiveMode::NonRecursive);
            }
        }
    }

    (watcher, interesting)
}

#[cfg(not(target_os = "macos"))]
fn init_x11() -> Result<X11Init, Box<dyn std::error::Error>> {
    let (conn, screen_num) = RustConnection::connect(None)?;
    let conn = Arc::new(conn);
    let screen = conn.setup().roots[screen_num].clone();

    let (dpi, dpr) = context_dpi_dpr(&conn, screen.root);

    // `_settled`, not `build_output_map`: right after login RandR can report a
    // transiently wrong CRTC `y` before display negotiation settles, and a panel's
    // position is resolved once here and never re-queried afterward (issue #537).
    let output_map = tauler::x11::outputs::build_output_map_settled(&conn, screen.root);

    // RandR answers 0 when no output is marked primary, and `GetOutputInfo(0)`
    // is a protocol error — so a bare X server (Xvfb, a session started by hand)
    // used to take tauler down before it drew anything. `resolve_primary_output_name`
    // already falls back to `fallback_output_name` for that case, and is the
    // same resolution the runtime output-change handler re-runs later, so the
    // two can never disagree (issue #525 bug #3).
    let output_name = resolve_primary_output_name(&conn, screen.root, &output_map);

    let root_screen_width = screen.width_in_pixels as u32;
    let root_screen_height = screen.height_in_pixels as u32;

    let (screen_width_logical, screen_height_logical) = output_map
        .get(&output_name)
        .map(|o| {
            (
                (o.width as f32 / dpr).round() as u32,
                (o.height as f32 / dpr).round() as u32,
            )
        })
        .unwrap_or((
            screen.width_in_pixels as u32,
            screen.height_in_pixels as u32,
        ));

    conn.change_window_attributes(
        screen.root,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    let xrootpmap_atom: Option<u32> = conn
        .intern_atom(false, b"_XROOTPMAP_ID")
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom);
    let panel_ctx = PanelContext {
        conn: Arc::clone(&conn),
        root: screen.root,
        depth: screen.root_depth,
        root_visual: screen.root_visual,
        black_pixel: screen.black_pixel,
        dpr,
        xrootpmap_atom,
        output_map: Arc::new(output_map),
        dpi,
        output_name,
        screen_width_logical,
        screen_height_logical,
        root_screen_width,
        root_screen_height,
        root_bg: None,
    };

    let jsx_ctx = serde_json::json!({
        "output": panel_ctx.output_name,
        "dpi": dpi,
        "screen_width": screen_width_logical,
        "screen_height": screen_height_logical,
    });

    Ok(X11Init { panel_ctx, jsx_ctx })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("pkg") {
        return run_pkg_subcommand(&args);
    }

    init_logging();

    let log_path = {
        let home = std::env::var("HOME").unwrap_or_default();
        format!("{home}/.local/share/tauler-crash.log")
    };
    install_panic_hook(log_path.clone());

    let exe_path = std::env::current_exe().unwrap_or_default();

    let home = std::env::var("HOME").unwrap_or_default();
    let config_dir = std::path::PathBuf::from(&home).join(".config/tauler");

    // `layout.op.mdx` if it exists, else the legacy `layout.jsx` + `config.yaml` pair,
    // else nothing configured yet (`docs/adr/0036`) — decided once, here, for the
    // process's lifetime; a reload only re-detects if this is `None`.
    let layout_source = tauler::layout_source::LayoutSource::detect(&config_dir);
    let font_config = app::load_layout_or_exit(layout_source.as_ref())
        .map(|l| l.config.fonts)
        .unwrap_or_default();

    let last_tick = Arc::new(std::sync::atomic::AtomicU64::new(0));
    spawn_freeze_watchdog(Arc::clone(&last_tick), log_path);

    // `mut` only on the platforms that call `run` on it here; macOS hands it to
    // the presenter, which owns the main thread and runs the loop on a worker.
    #[cfg_attr(target_os = "macos", allow(unused_mut))]
    let (mut data_loop, handle) = DataLoop::new();
    // Everything that has work for the loop holds one of these; it is what ends
    // the loop's wait, so nothing sits in a channel until the supervision timer.
    let notifier = data_loop.notifier();

    let (reload_tx, reload_rx) = mpsc::channel::<()>();
    let (bin_reload_tx, bin_reload_rx) = mpsc::channel::<()>();
    // Cloned before the move below: the fetch manager needs its own sender on
    // the exact channel a file watcher already wakes, so a package fetch
    // completing retries the layout the same way any other reload does
    // (`docs/adr/0041`).
    let fetch_manager = Arc::new(tauler::pkg::fetch_manager::FetchManager::new(
        reload_tx.clone(),
    ));
    let pkg_cache_root = std::path::PathBuf::from(&home).join(".cache/tauler/pkg");
    // Same channel as the fetch manager: a finished d3 download retries the
    // layout like a finished Package fetch does.
    let d3_fetcher = Arc::new(tauler::d3_figure::fetch::Fetcher::from_env(
        &std::path::PathBuf::from(&home).join(".cache/tauler"),
        reload_tx.clone(),
    ));
    let (_watcher, interesting) = setup_file_watchers(
        &config_dir,
        &exe_path,
        reload_tx,
        bin_reload_tx,
        notifier.clone(),
    );

    let module_event_txs = data_loop.event_txs_handle();

    let (item_tx, item_rx) = mpsc::channel::<((String, Option<String>), String)>();
    let stop = Arc::new(AtomicBool::new(false));
    let rx = TickReceivers {
        item_rx,
        bin_reload_rx,
        reload_rx,
    };
    let backend = detect_backend();

    init_global_ctx(font_config);

    let termination = Termination::install(Arc::clone(&stop), notifier.clone())?;

    // AppKit owns the main thread, so `App` moves to a worker thread.
    #[cfg(target_os = "macos")]
    presenter::macos::run(presenter::macos::MacBoot {
        data_loop,
        handle,
        rx,
        item_tx,
        config_dir,
        layout_source,
        module_event_txs,
        stop: Arc::clone(&stop),
        last_tick,
        watcher: Arc::clone(&_watcher),
        interesting: interesting.clone(),
        fetch_manager: Arc::clone(&fetch_manager),
        pkg_cache_root: pkg_cache_root.clone(),
        d3_fetcher: Arc::clone(&d3_fetcher),
    })?;

    #[cfg(not(target_os = "macos"))]
    if backend == "wayland" {
        tracing::info!("display backend: Wayland");
        let server = WaylandDisplayServer::connect()?;
        let mut app = App::new_wayland(
            server,
            handle,
            rx,
            config_dir,
            layout_source,
            Arc::clone(&module_event_txs),
            Arc::clone(&stop),
            Arc::clone(&last_tick),
            Arc::clone(&_watcher),
            interesting.clone(),
            notifier.clone(),
            Arc::clone(&fetch_manager),
            pkg_cache_root.clone(),
            Arc::clone(&d3_fetcher),
        );
        data_loop.run(
            Arc::clone(&stop),
            move |item: StreamItem| {
                let _ = item_tx.send((item.key, item.line));
            },
            move || app.tick(),
        );
    } else {
        tracing::info!("display backend: X11");
        let x11 = init_x11()?;
        let mut app = App::new_x11(
            x11,
            handle,
            rx,
            config_dir,
            layout_source,
            module_event_txs,
            Arc::clone(&stop),
            Arc::clone(&last_tick),
            Arc::clone(&_watcher),
            interesting.clone(),
            notifier.clone(),
            Arc::clone(&fetch_manager),
            pkg_cache_root.clone(),
            Arc::clone(&d3_fetcher),
        );
        data_loop.run(
            Arc::clone(&stop),
            move |item: StreamItem| {
                let _ = item_tx.send((item.key, item.line));
            },
            move || app.tick(),
        );
    }

    // run() returned because stop was set (binary reload or a signal). App::drop has taken
    // the surfaces and the presenter down; the subprocesses are separate and
    // have to go before `exec`, which keeps the PID and runs no destructors.
    // Anything still tracked would survive into the new image as a child it
    // holds no handle to, and so could never be reaped — a permanent zombie the
    // moment it exits.
    // macOS moved the loop into the presenter's worker thread, which shuts it
    // down there instead — `data_loop` is not ours to touch by this point.
    #[cfg(not(target_os = "macos"))]
    data_loop.shutdown();

    termination.end_if_signalled();

    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(&exe_path);
    cmd.env("TAULER_BACKEND", backend);
    if let Ok(mtime) = std::fs::metadata(&exe_path).and_then(|m| m.modified()) {
        if let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) {
            cmd.env("TAULER_EXE_MTIME_NS", dur.as_nanos().to_string());
        }
    }
    let _ = cmd.exec();

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Claim: reloads still fire when the config directory is reached through a
    /// symlink (a dotfiles checkout linked into `~/.config`). Guards the
    /// canonicalization in `setup_file_watchers` against breaking the
    /// event-to-path match on platforms that report the watched form (inotify).
    #[test]
    fn layout_reload_fires_when_config_dir_is_a_symlink() {
        let root = tempfile::Builder::new()
            .prefix("config-symlink-")
            .tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target"))
            .expect("tempdir");
        let real = root.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let exe = real.join("fake-exe");
        std::fs::write(&exe, "").unwrap();

        let (reload_tx, reload_rx) = mpsc::channel();
        let (bin_tx, _bin_rx) = mpsc::channel();
        let (wake_tx, _wake_rx) = mpsc::sync_channel(16);
        let _w = setup_file_watchers(&link, &exe, reload_tx, bin_tx, wake_tx);

        let layout = link.join("layout.op.mdx");
        let mut fired = false;
        for i in 0..50 {
            let tmp = link.join("layout.tmp");
            std::fs::write(&tmp, format!("v{i}")).unwrap();
            std::fs::rename(&tmp, &layout).unwrap();
            if reload_rx
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_ok()
            {
                fired = true;
                break;
            }
        }
        assert!(fired, "an atomic replace through the symlink must reload");
    }
}
