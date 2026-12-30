---
title: Run Tauler
description: Where Tauler looks for its files, which display server it picks, what reloads on its own, and where it writes when something goes wrong.
---

You want your panels on screen, and you want to know what to do when something goes
wrong. Run `tauler` with no arguments. It reads your layout file, draws your panels, and
keeps running until you stop it.

```sh
tauler
```

## Put your files in the config directory [#where-the-files-are]

Tauler reads `$HOME/.config/tauler`. The path is fixed: Tauler does not consult
`XDG_CONFIG_HOME`.

Two layouts are recognised, and Tauler picks one when it starts:

1. `layout.op.mdx`, if it exists. Theme and fonts live in its frontmatter. This is the
   format [the layout file](/docs/layout-file/) describes.
2. Otherwise the legacy pair: `layout.jsx` for the layout and, optionally, `config.yaml`
   beside it for the theme and fonts.

**The choice is made once.** If you start Tauler on `layout.jsx` and later create a
`layout.op.mdx`, Tauler keeps using `layout.jsx` until you restart it.

If neither exists, Tauler starts, draws nothing, and logs that no layout file was found.
**Create `$HOME/.config/tauler` before you start Tauler.** A layout file created there
later is then picked up without a restart.

## Choose a display server [#which-display-server-it-uses]

Tauler picks a backend when it starts. See [Backends](/docs/backends/) for how each one
behaves.

| Situation | Backend |
|---|---|
| macOS | macOS, always |
| `TAULER_BACKEND=wayland` | Wayland |
| `TAULER_BACKEND` set to any other value | X11 |
| `TAULER_BACKEND` unset, `WAYLAND_DISPLAY` set | Wayland |
| neither set | X11 |

`TAULER_BACKEND` wins over `WAYLAND_DISPLAY`. A typo such as `TAULER_BACKEND=waylnd`
selects X11, not an error.

```sh
TAULER_BACKEND=x11 tauler     # force X11 inside a Wayland session (needs an X server)
```

## Edit without restarting [#what-reloads-on-its-own]

Tauler re-reads the layout when any of these changes:

- `layout.op.mdx`, `layout.jsx` and `config.yaml` in the config directory
- every file your layout imports
- the theme file, when `theme.file` names one

You do not restart Tauler for any of these. An editor that saves by replacing the file,
and `chezmoi apply`, both count as a change.

A reload is a cold start. Every subprocess restarts (see
[Programs](/docs/data/programs/)), and all stream values are cleared. See
[the layout file](/docs/layout-file/).

### Recover from a bad edit [#a-bad-edit-keeps-what-you-have]

**A reload that fails keeps the running layout.** Tauler writes the reason to the log.
Fix the file and save again. A reload fails on:

- a syntax error,
- an error when the new layout first runs,
- a layout that is still loading, or still on its first run, after 2 seconds,
- unreadable frontmatter,
- an invalid `config.yaml`.

The new layout first runs before any stream values arrive. An error that shows up only
later, once data comes in, is logged, and the new layout stays.

**A later run that fails keeps what is on screen.** Its clicks and drags keep working. A run
that takes longer than 2 seconds is stopped and counts as failed, so an endless loop does
not freeze Tauler for good. Tauler tries again the next time a value changes.

A theme that cannot be loaded does not stop a reload. The new layout runs with the
colours already on screen, and the reason is logged. A new `theme.mode` value still
applies.

**At startup there is nothing to keep.** A bad `theme.file`, an unknown `theme.name`,
unreadable frontmatter, or an invalid `config.yaml` stops Tauler. The reason goes to
standard error.

A layout that throws, or that is stopped after 2 seconds, does not stop Tauler. It shows
nothing and logs the reason. Fix the file and save it, and the layout appears.

### Install a new Tauler binary [#a-new-tauler-binary-restarts-tauler]

Tauler watches its own executable. When the file is replaced, Tauler shuts down its
panels and subprocesses and starts the new binary in the same process. Installing a new
version needs no restart from you.

**Replace the binary atomically.** Copy it to a temporary name and rename it over the old
one, so Tauler never sees a half-written file.

## Read the logs [#logs]

Tauler logs to standard error at level `info`. Set `RUST_LOG` to change it, for example
`RUST_LOG=debug tauler`. To keep the log in a file, run `tauler 2> tauler.log`.

A [failure that stops Tauler at startup](#a-bad-edit-keeps-what-you-have) is also printed
as a plain `tauler: ...` line on standard error. You see it even when `RUST_LOG` hides
log lines.

## Find crash and freeze reports [#when-it-crashes-or-freezes]

Two things append to `$HOME/.local/share/tauler-crash.log`:

- An internal error (a panic) writes `PANIC: panicked at` followed by the source
  location, then the message on the next line. A crash from a signal, such as a
  segfault, writes nothing.
- A watchdog checks every 10 seconds whether the main loop is still running. If it has
  not completed a turn for more than 10 seconds, it writes
  `FREEZE: main loop stalled for Ns`, where `N` is the number of seconds.

**The watchdog only reports.** It does not restart or stop Tauler.

## Update packages [#updating-packages]

`tauler pkg update` does not start Tauler's panels and does not touch a running Tauler.
[Packages](/docs/packages/#updating-a-pin) says what it re-resolves and rewrites.
