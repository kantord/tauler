//! The window: input goes in, the shown machine's frames come out.
use std::collections::{HashSet, VecDeque};
use std::num::NonZeroU32;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use clap::{Parser, ValueEnum};
use rustix::event::{poll, PollFd, PollFlags};
use taulerbox::workspaces::Workspaces;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::platform::scancode::PhysicalKeyExtScancode;
use winit::window::{Window, WindowId};

use crate::desktop::{Area, Changed, Desktop};
use crate::ipc::{self, Client, Request};
use crate::sway::{FromSway, Sway};

/// How long the old machine stays on screen while the new one draws the workspace that was
/// asked for. Without it the new machine's old workspace would flash by first. A machine
/// slower than this is shown as it is.
const SWITCH_DEADLINE: Duration = Duration::from_millis(150);

/// Shows several machines' Sway desktops in one window, with one list of workspaces.
#[derive(Parser)]
#[command(name = "switch")]
struct Args {
    /// `NAME=DIR`, once per machine. DIR holds the machine's `wayland.sock` and `sway.sock`.
    #[arg(long = "machine", required = true, value_parser = pair)]
    machines: Vec<(String, String)>,

    /// `WORKSPACE=MACHINE`: where a workspace that does not exist yet is created. Without a
    /// pin that is the machine on screen.
    #[arg(long = "pin", value_parser = pair)]
    pins: Vec<(String, String)>,

    /// Where to create taulerbox's own IPC socket, for `swaymsg -s`.
    #[arg(long)]
    socket: Option<PathBuf>,

    /// The key that, held with a digit, switches workspace, and with Shift moves the
    /// focused window there.
    #[arg(long, value_enum, default_value = "super")]
    modifier: Modifier,

    /// The window's first size, as `WIDTHxHEIGHT`.
    #[arg(long, default_value = "1280x720", value_parser = size)]
    size: (u32, u32),
}

#[derive(Clone, Copy, ValueEnum)]
enum Modifier {
    Super,
    Alt,
    Ctrl,
}

fn pair(value: &str) -> Result<(String, String), String> {
    match value.split_once('=') {
        Some((a, b)) if !a.is_empty() && !b.is_empty() => Ok((a.into(), b.into())),
        _ => Err("expected two parts joined by `=`".into()),
    }
}

fn size(value: &str) -> Result<(u32, u32), String> {
    value
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .ok_or_else(|| "expected WIDTHxHEIGHT".into())
}

enum Wake {
    /// A machine's Wayland connection has something to read.
    Wayland,
    Sway(usize, FromSway),
    Ipc(Request, Client),
}

struct Machine {
    name: String,
    sway_socket: PathBuf,
    desktop: Desktop,
    sway: Option<Sway>,
    /// Commands sent and not yet answered, oldest first.
    running: VecDeque<Running>,
}

struct Running {
    client: Option<Client>,
    switch: bool,
}

/// A workspace switch on its way to the screen.
struct Switch {
    machine: usize,
    asked: Instant,
    /// The frame count that the switched workspace's first frame will exceed.
    before: u64,
    /// When Sway said it had switched.
    answered: Option<Instant>,
    /// The machine was already on that workspace, so its kept frame is the right one.
    kept: bool,
}

type Canvas = softbuffer::Surface<Rc<Window>, Rc<Window>>;

struct App {
    machines: Vec<Machine>,
    workspaces: Workspaces,
    /// The machine on screen. Input already goes to `workspaces.current()`, which is ahead
    /// of this one while a switch is on its way.
    shown: usize,
    switch: Option<Switch>,
    /// When the shown machine may draw again: one screen refresh after it last did.
    next_frame: Instant,
    refresh: Duration,
    /// The window holds something other than the shown machine's last frame.
    stale: bool,
    subscribers: Vec<Client>,
    modifier: Modifier,
    modifiers: ModifiersState,
    /// Keys that are physically down and were passed on, in the order they went down.
    held: Vec<u32>,
    /// Keys that are down but were taken as a shortcut.
    taken: HashSet<u32>,
    pointer: Option<(f64, f64)>,
    focused: bool,
    size: (u32, u32),
    window: Option<(Rc<Window>, Canvas)>,
    proxy: EventLoopProxy<Wake>,
    /// Tells the waiting thread that everything readable has been read.
    handled: mpsc::Sender<()>,
    failure: Option<anyhow::Error>,
}

pub fn run() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "switch=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let args = Args::parse();
    let names = args.machines.iter().map(|(name, _)| name.clone()).collect();
    let workspaces = Workspaces::new(names, args.pins)
        .map_err(|e| anyhow::anyhow!("a pin names a machine that does not exist: {e:?}"))?;

    let mut machines = Vec::new();
    let mut fds = Vec::new();
    for (name, dir) in args.machines {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let socket = fresh_socket(dir.join("wayland.sock"))?;
        let mut desktop = Desktop::listen(socket, args.size)
            .with_context(|| format!("listening for machine `{name}`"))?;
        fds.extend(desktop.wait_fds()?);
        machines.push(Machine {
            name,
            sway_socket: dir.join("sway.sock"),
            desktop,
            sway: None,
            running: VecDeque::new(),
        });
    }

    let event_loop = EventLoop::<Wake>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    let (handled, wait_handled) = mpsc::channel();
    watch(fds, proxy.clone(), wait_handled);
    if let Some(socket) = args.socket {
        let listener = UnixListener::bind(fresh_socket(socket)?)?;
        let proxy = proxy.clone();
        ipc::serve(listener, move |request, client| {
            let _ = proxy.send_event(Wake::Ipc(request, client));
        });
    }

    let mut app = App {
        machines,
        workspaces,
        shown: 0,
        switch: None,
        next_frame: Instant::now(),
        refresh: Duration::from_nanos(1_000_000_000 / 60),
        stale: true,
        subscribers: Vec::new(),
        modifier: args.modifier,
        modifiers: ModifiersState::empty(),
        held: Vec::new(),
        taken: HashSet::new(),
        pointer: None,
        focused: false,
        size: args.size,
        window: None,
        proxy,
        handled,
        failure: None,
    };
    event_loop.run_app(&mut app)?;
    app.failure.map_or(Ok(()), Err)
}

/// Clears away the socket an earlier run left behind, but nothing that is not a socket.
fn fresh_socket(path: PathBuf) -> anyhow::Result<PathBuf> {
    use std::os::unix::fs::FileTypeExt;
    match std::fs::symlink_metadata(&path) {
        Ok(found) if found.file_type().is_socket() => std::fs::remove_file(&path)?,
        Ok(_) => anyhow::bail!("{} exists and is not a socket", path.display()),
        Err(_) => {}
    }
    Ok(path)
}

/// Wakes the window whenever a machine sends something. winit owns the main thread's wait
/// and has no way to add to it.
fn watch(fds: Vec<OwnedFd>, proxy: EventLoopProxy<Wake>, handled: mpsc::Receiver<()>) {
    thread::spawn(move || loop {
        let mut waits: Vec<_> = fds
            .iter()
            .map(|fd| PollFd::new(fd, PollFlags::IN))
            .collect();
        match poll(&mut waits, None) {
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return tracing::error!("cannot wait for the machines: {e}"),
            Ok(_) => {}
        }
        if proxy.send_event(Wake::Wayland).is_err() || handled.recv().is_err() {
            return;
        }
    });
}

impl App {
    fn read_machines(&mut self) {
        for index in 0..self.machines.len() {
            let machine = &mut self.machines[index];
            let (before, was_connected) = (machine.desktop.frames(), machine.desktop.connected());
            if let Err(e) = machine.desktop.dispatch() {
                tracing::warn!("machine `{}`: {e}", machine.name);
            }
            let arrived = machine.desktop.frames() != before;
            if machine.desktop.connected() != was_connected {
                tracing::info!(connected = !was_connected, "machine `{}`", machine.name);
                if was_connected {
                    machine.sway = None;
                }
                self.focus_input();
                self.repaint_all(index);
            }
            if arrived {
                self.connect_sway(index);
                self.frame_arrived(index);
            }
        }
        let _ = self.handled.send(());
    }

    /// Sway's IPC is certain to be up once it has drawn, so a frame is the time to connect.
    fn connect_sway(&mut self, index: usize) {
        let machine = &mut self.machines[index];
        if machine.sway.is_some() {
            return;
        }
        let proxy = self.proxy.clone();
        match Sway::connect(&machine.sway_socket, move |from| {
            let _ = proxy.send_event(Wake::Sway(index, from));
        }) {
            Ok(sway) => machine.sway = Some(sway),
            Err(e) => tracing::warn!("machine `{}`: no Sway IPC yet: {e}", machine.name),
        }
    }

    fn frame_arrived(&mut self, index: usize) {
        if index == self.shown {
            self.request_redraw();
        }
        let frames = self.machines[index].desktop.frames();
        if let Some(Switch {
            machine,
            before,
            answered: Some(_),
            ..
        }) = &self.switch
        {
            if *machine == index && frames > *before {
                self.show_switched();
            }
        }
    }

    /// Runs a command from the keyboard or from an IPC client on the machine it belongs to.
    fn run(&mut self, command: &str, client: Option<Client>) {
        let route = match self.workspaces.route(command) {
            Ok(route) => route,
            Err(e) => return refuse(client, &format!("{e:?}")),
        };
        let machine = &self.machines[route.machine];
        let Some(sway) = &machine.sway else {
            return refuse(
                client,
                &format!("machine `{}` is not connected", machine.name),
            );
        };
        tracing::debug!("{}: {}", machine.name, route.command);
        let frames = machine.desktop.frames();
        if route.machine != self.workspaces.current()
            && machine.running.is_empty()
            && self.workspaces.is_already_there(&route)
        {
            // Nothing to ask of that Sway, and asking could even be wrong: with
            // `workspace_auto_back_and_forth` it would leave the workspace again.
            let now = Instant::now();
            self.switch = Some(Switch {
                machine: route.machine,
                asked: now,
                before: frames,
                answered: Some(now),
                kept: true,
            });
            self.workspaces.set_current(route.machine);
            self.focus_input();
            self.show_switched();
            if let Some(client) = client {
                client.reply(&serde_json::json!([{"success": true}]));
            }
            return;
        }
        let switch = first_word_is(&route.command, "workspace");
        sway.run(route.command);
        if switch {
            self.switch = Some(Switch {
                machine: route.machine,
                asked: Instant::now(),
                before: frames,
                answered: None,
                kept: false,
            });
            if route.machine != self.workspaces.current() {
                self.workspaces.set_current(route.machine);
                self.focus_input();
            }
        }
        (self.machines[route.machine].running).push_back(Running { client, switch });
    }

    fn heard(&mut self, index: usize, from: FromSway) {
        match from {
            FromSway::Workspaces(workspaces) => {
                self.workspaces.update(index, workspaces);
                self.list_changed();
            }
            FromSway::Ran(outcome) => {
                let Some(ran) = self.machines[index].running.pop_front() else {
                    return;
                };
                if let Some(client) = ran.client {
                    client.reply(&match &outcome {
                        Ok(()) => serde_json::json!([{"success": true}]),
                        Err(e) => serde_json::json!([{"success": false, "error": e}]),
                    });
                }
                if let Err(e) = outcome {
                    tracing::warn!("machine `{}`: {e}", self.machines[index].name);
                }
                if ran.switch {
                    self.switch_answered(index);
                }
            }
            FromSway::Gone => {
                let machine = &mut self.machines[index];
                machine.sway = None;
                for ran in machine.running.drain(..) {
                    refuse(ran.client, "the machine went away");
                }
                self.workspaces.update(index, Vec::new());
                self.list_changed();
            }
        }
    }

    fn switch_answered(&mut self, index: usize) {
        // An earlier switch's answer, overtaken by the one now on its way.
        if self.machines[index].running.iter().any(|r| r.switch) {
            return;
        }
        let desktop = &mut self.machines[index].desktop;
        let Some(switch) = self.switch.as_mut().filter(|s| s.machine == index) else {
            return;
        };
        switch.answered = Some(Instant::now());
        if desktop.wants_next_frame() {
            // Held back until now, so that the next frame cannot be one of the workspace
            // being left. Whatever arrived before this was.
            switch.before = desktop.frames();
            desktop.allow_next_frame();
            desktop.flush();
        } else if desktop.frames() > switch.before {
            // Nothing was holding this machine back, and its frame overtook its answer.
            self.show_switched();
        }
    }

    /// Puts the switched-to machine on screen, whether or not its new frame has arrived.
    fn show_switched(&mut self) {
        let Some(switch) = &self.switch else { return };
        if self.shown != switch.machine {
            self.shown = switch.machine;
            self.stale = true;
        }
        self.request_redraw();
        self.list_changed();
    }

    /// Gives the keyboard and pointer to the current machine and takes them from the rest.
    fn focus_input(&mut self) {
        let modifiers: Vec<u32> = (self.held.iter().copied())
            .filter(|code| is_modifier(*code))
            .collect();
        let current = self.workspaces.current();
        for (index, machine) in self.machines.iter_mut().enumerate() {
            let has_it = index == current;
            let held = (has_it && self.focused).then_some(modifiers.as_slice());
            machine.desktop.focus_keyboard(held);
            machine.desktop.pointer_to(self.pointer.filter(|_| has_it));
            machine.desktop.flush();
        }
    }

    fn list_changed(&mut self) {
        self.subscribers.retain(Client::workspaces_changed);
        if let Some((window, _)) = &self.window {
            let machine = &self.machines[self.workspaces.current()].name;
            let merged = self.workspaces.merged();
            let workspace = merged.iter().find(|w| w.focused);
            let workspace = workspace.map_or("", |w| w.name.as_str());
            window.set_title(&format!("taulerbox: {workspace} on {machine}"));
        }
    }

    fn answer(&mut self, request: Request, client: Client) {
        match request {
            Request::Run(command) => self.run(&command, Some(client)),
            Request::Workspaces => {
                client.reply(&self.workspace_list());
            }
            Request::Subscribe => {
                client.reply(&serde_json::json!({"success": true}));
                self.subscribers.push(client);
            }
        }
    }

    /// The merged list in Sway's own format, with the machine as the output.
    fn workspace_list(&self) -> serde_json::Value {
        let (width, height) = self.size;
        let workspaces = self.workspaces.merged();
        let entries = workspaces.iter().enumerate().map(|(id, w)| {
            let machine = &self.machines[w.machine].name;
            serde_json::json!({
                "id": id + 1, "num": w.num, "name": w.name, "focused": w.focused,
                "visible": w.focused, "urgent": w.urgent, "output": machine,
                "machine": machine, "layout": "splith", "orientation": "horizontal",
                "representation": null, "focus": [],
                "rect": {"x": 0, "y": 0, "width": width, "height": height},
            })
        });
        entries.collect()
    }

    fn request_redraw(&self) {
        if let Some((window, _)) = &self.window {
            window.request_redraw();
        }
    }

    fn repaint_all(&mut self, index: usize) {
        if index == self.shown {
            self.stale = true;
            self.request_redraw();
        }
    }

    fn paint(&mut self) -> anyhow::Result<()> {
        let Some((_, surface)) = &mut self.window else {
            return Ok(());
        };
        let started = Instant::now();
        let (width, height) = self.size;
        let fail = |e: softbuffer::SoftBufferError| anyhow::anyhow!("drawing the window: {e}");
        let nonzero = |n| NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN);
        surface
            .resize(nonzero(width), nonzero(height))
            .map_err(fail)?;
        let mut target = surface.buffer_mut().map_err(fail)?;
        let desktop = &mut self.machines[self.shown].desktop;

        // Only a target that still holds the previous frame can take just the changes.
        let changed = desktop.take_changed();
        let areas: Vec<Area> = match changed {
            Changed::Areas(areas) if !self.stale && target.age() == 1 => areas,
            _ => {
                target.fill(0);
                vec![(0, 0, width, height)]
            }
        };
        let copied = desktop.copy_frame(&mut target, (width, height), &areas);
        let damage: Vec<softbuffer::Rect> = (areas.iter())
            .filter_map(|&(x, y, w, h)| {
                let (w, h) = (w.min(width.checked_sub(x)?), h.min(height.checked_sub(y)?));
                Some(softbuffer::Rect {
                    x,
                    y,
                    width: NonZeroU32::new(w)?,
                    height: NonZeroU32::new(h)?,
                })
            })
            .collect();
        if damage.is_empty() {
            drop(target);
        } else {
            target.present_with_damage(&damage).map_err(fail)?;
        }
        self.stale = false;
        tracing::trace!(
            pixels = copied.unwrap_or(0),
            took_us = started.elapsed().as_micros() as u64,
            "frame"
        );
        self.finish_switch();
        Ok(())
    }

    /// The Trace of a switch: from the key to the frame handed to the display server.
    fn finish_switch(&mut self) {
        let frames = self.machines[self.shown].desktop.frames();
        let done = self.switch.take_if(|s| {
            s.machine == self.shown
                && s.answered.is_some_and(|at| {
                    s.kept || frames > s.before || at.elapsed() >= SWITCH_DEADLINE
                })
        });
        if let Some(Switch {
            asked,
            before,
            answered: Some(answered),
            kept,
            ..
        }) = done
        {
            tracing::debug!(
                total_ms = asked.elapsed().as_secs_f64() * 1e3,
                sway_ms = (answered - asked).as_secs_f64() * 1e3,
                fresh = frames > before,
                kept,
                "switched"
            );
        }
    }

    /// Sends what is due and says when the next thing is.
    fn next_deadline(&mut self) -> Option<Instant> {
        let now = Instant::now();
        let switch_deadline = (self.switch.as_ref())
            .and_then(|s| s.answered)
            .map(|at| at + SWITCH_DEADLINE);
        if switch_deadline.is_some_and(|at| at <= now) {
            self.show_switched();

            self.finish_switch();
        }
        let mut next = switch_deadline.filter(|at| *at > now);

        let desktop = &mut self.machines[self.shown].desktop;
        if desktop.wants_next_frame() {
            if self.next_frame <= now {
                desktop.allow_next_frame();
                desktop.flush();
                self.next_frame = now + self.refresh;
            } else {
                next = Some(next.map_or(self.next_frame, |n| n.min(self.next_frame)));
            }
        }
        next
    }

    fn key(&mut self, event: &KeyEvent) {
        let Some(code) = event.physical_key.to_scancode() else {
            return;
        };
        // The machine repeats held keys itself.
        if event.repeat {
            return;
        }
        let pressed = event.state == ElementState::Pressed;
        if !pressed && self.taken.remove(&code) {
            return;
        }
        if pressed {
            if let Some(command) = shortcut(self.modifier, self.modifiers, event.physical_key) {
                self.taken.insert(code);
                return self.run(&command, None);
            }
            self.held.push(code);
        } else {
            self.held.retain(|held| *held != code);
        }
        let desktop = &mut self.machines[self.workspaces.current()].desktop;
        desktop.key(code, pressed);
        desktop.flush();
    }

    fn resized(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.size = (size.width, size.height);
        for machine in &mut self.machines {
            machine.desktop.resize(self.size);
            machine.desktop.flush();
        }
        self.stale = true;
        self.request_redraw();
    }
}

fn refuse(client: Option<Client>, why: &str) {
    tracing::warn!("{why}");
    if let Some(client) = client {
        client.reply(&serde_json::json!([{"success": false, "error": why}]));
    }
}

fn first_word_is(command: &str, word: &str) -> bool {
    (command.split_whitespace().next()).is_some_and(|first| first.eq_ignore_ascii_case(word))
}

/// The command a key stands for, if it is one of taulerbox's own.
fn shortcut(modifier: Modifier, held: ModifiersState, key: PhysicalKey) -> Option<String> {
    let wanted = match modifier {
        Modifier::Super => ModifiersState::SUPER,
        Modifier::Alt => ModifiersState::ALT,
        Modifier::Ctrl => ModifiersState::CONTROL,
    };
    let PhysicalKey::Code(key) = key else {
        return None;
    };
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
        KeyCode::Digit0,
    ];
    let number = digits.iter().position(|digit| *digit == key)? + 1;
    if held == wanted {
        Some(format!("workspace number {number}"))
    } else if held == wanted | ModifiersState::SHIFT {
        Some(format!("move container to workspace number {number}"))
    } else {
        None
    }
}

/// Whether a Linux key code is a Ctrl, Shift, Alt or Super.
fn is_modifier(code: u32) -> bool {
    matches!(code, 29 | 42 | 54 | 56 | 97 | 100 | 125 | 126)
}

/// A mouse button as a Linux input event code.
fn button_code(button: MouseButton) -> Option<u32> {
    match button {
        MouseButton::Left => Some(0x110),
        MouseButton::Right => Some(0x111),
        MouseButton::Middle => Some(0x112),
        MouseButton::Back => Some(0x113),
        MouseButton::Forward => Some(0x114),
        MouseButton::Other(_) => None,
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let open = || -> anyhow::Result<_> {
            let attributes = Window::default_attributes()
                .with_title("taulerbox")
                .with_inner_size(PhysicalSize::new(self.size.0, self.size.1));
            let window = Rc::new(event_loop.create_window(attributes)?);
            let fail = |e| anyhow::anyhow!("preparing to draw: {e}");
            let context = softbuffer::Context::new(window.clone()).map_err(fail)?;
            let surface = softbuffer::Surface::new(&context, window.clone()).map_err(fail)?;
            Ok((window, surface))
        };
        match open() {
            Ok((window, surface)) => {
                let monitor = window.current_monitor();
                if let Some(rate) = monitor.and_then(|m| m.refresh_rate_millihertz()) {
                    self.refresh = Duration::from_nanos(1_000_000_000_000 / u64::from(rate.max(1)));
                }
                let size = window.inner_size();
                self.window = Some((window, surface));
                self.resized(size);
            }
            Err(e) => {
                self.failure = Some(e);
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, wake: Wake) {
        match wake {
            Wake::Wayland => self.read_machines(),
            Wake::Sway(machine, from) => self.heard(machine, from),
            Wake::Ipc(request, client) => self.answer(request, client),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let current = self.workspaces.current();
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.resized(size),
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.paint() {
                    self.failure = Some(e);
                    event_loop.exit();
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event, .. } => self.key(&event),
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if !focused {
                    self.held.clear();
                    self.taken.clear();
                }
                self.focus_input();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = Some((position.x, position.y));
                let desktop = &mut self.machines[current].desktop;
                desktop.pointer_to(self.pointer);
                desktop.flush();
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer = None;
                let desktop = &mut self.machines[current].desktop;
                desktop.pointer_to(None);
                desktop.flush();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(code) = button_code(button) {
                    let desktop = &mut self.machines[current].desktop;
                    desktop.button(code, state == ElementState::Pressed);
                    desktop.flush();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let desktop = &mut self.machines[current].desktop;
                // winit's positive is up and left, Wayland's is down and right.
                match delta {
                    MouseScrollDelta::LineDelta(x, y) => {
                        desktop.scroll_notches(f64::from(-x), f64::from(-y));
                    }
                    MouseScrollDelta::PixelDelta(by) => desktop.scroll_pixels(-by.x, -by.y),
                }
                desktop.flush();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(match self.next_deadline() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: PhysicalKey = PhysicalKey::Code(KeyCode::Digit2);

    #[test]
    fn a_digit_is_a_shortcut_only_with_exactly_the_modifier() {
        let run = |held| shortcut(Modifier::Super, held, TWO);
        assert_eq!(
            run(ModifiersState::SUPER).as_deref(),
            Some("workspace number 2")
        );
        assert_eq!(
            run(ModifiersState::SUPER | ModifiersState::SHIFT).as_deref(),
            Some("move container to workspace number 2")
        );
        assert_eq!(run(ModifiersState::empty()), None);
        assert_eq!(run(ModifiersState::SUPER | ModifiersState::CONTROL), None);
    }

    #[test]
    fn only_a_workspace_command_counts_as_a_switch() {
        assert!(first_word_is("Workspace number 2", "workspace"));
        assert!(!first_word_is("move container to workspace 2", "workspace"));
    }
}
