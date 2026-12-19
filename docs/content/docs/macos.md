---
title: macOS
description: Running Tauler on macOS with AeroSpace — experimental, and what to expect.
---

:::danger[Experimental]
macOS support is experimental and the experience is rough. It is worth your time only if
you already run [AeroSpace](https://nikitabobko.github.io/AeroSpace/) and enjoy tinkering
with it. If you want a status bar that simply works, use
[SketchyBar](https://github.com/FelixKratz/SketchyBar).

- **One measurement is manual.** You read the screen's top inset and paste the values it
  implies into two files.
  Under i3, `<I3Layout>` works the gaps out from your panel sizes.
- **Native fullscreen is unhandled.** A window sent to its own Space with
  `macos-native-fullscreen` may not behave sensibly with Tauler.
- **No end-to-end tests.** The Linux backend is tested end-to-end on every pull request. On
  macOS, CI builds and lints Tauler and runs the tests that need no desktop, so regressions in
  what you see on screen are found by you.
- **AeroSpace is pre-1.0** and ships beta builds only.
:::

You get your layout drawn by the same renderer as every other platform, with live AeroSpace
workspaces and click-to-switch. It stays put across workspace switches and is never tiled.

![A macOS desktop under AeroSpace: a workspace rail down the left with pills for main, code,
web, chat and files, a clock at the bottom, and two terminal windows tiled side by side over
a purple gradient](../../src/assets/macos-split-terminals.png)

The rail is a Tauler panel; the gradient behind it is a Tauler `<wallpaper>`. Everything
between them is AeroSpace tiling ordinary windows.

## 1. Install

AeroSpace must be **0.21.0-Beta or newer** — older builds have no `aerospace subscribe`,
which is what drives Tauler.

```sh
brew install --cask nikitabobko/tap/aerospace
aerospace subscribe --help          # a usage line means you are new enough

cargo install --path .              # tauler
cargo install --path tauler-aerospace
```

If `subscribe` prints `Unrecognized subcommand`, run `brew upgrade --cask aerospace`.

## 2. Copy the example

[`examples/macos-aerospace`](https://github.com/kantord/tauler/tree/main/examples/macos-aerospace)
is a small dotfiles repo — a `home/` tree you copy over your own. It configures both halves,
because a desktop is more than Tauler.

```
home/.config/tauler/layout.op.mdx       the rail, theme and font
home/.config/aerospace/aerospace.toml   the space the rail sits in
```

Read it first: the AeroSpace config is a minimal one and will replace yours.

```sh
git clone https://github.com/kantord/tauler
cd tauler/examples/macos-aerospace
cp -r home/. ~/
```

## 3. Set the one manual number

AeroSpace lays windows out inside `NSScreen.visibleFrame`. The rail has to start at the
same offset, or the two will not line up. This prints every value you need:

```sh
osascript -l JavaScript -e 'ObjC.import("AppKit"); var s = $.NSScreen.mainScreen;
  var i = s.frame.origin.y + s.frame.size.height - s.visibleFrame.origin.y - s.visibleFrame.size.height;
  ["layout.op.mdx:  MENU_BAR = " + i,
   "aerospace.toml:  inner.horizontal = " + Math.round(i / 2),
   "aerospace.toml:  inner.vertical = " + Math.round(i / 2),
   "aerospace.toml:  outer.top = 0",
   "aerospace.toml:  outer.bottom = " + i,
   "aerospace.toml:  outer.right = " + i,
   "aerospace.toml:  outer.left = " + (148 - 10 + i)].join("\n")'
```

Paste those values in, then:

```sh
aerospace reload-config
tauler
```

You should get a gradient across the whole screen, a rail of workspace pills down the left,
and your tiled windows floating inside it.

:::note
Re-run that command whenever you change display scaling. The inset is measured in points,
and on a notched Mac the notch is a fixed physical size — so a denser scaling fits *more*
points inside it, and every value derived from it moves.

Tauler should report the usable area itself and delete this whole step:
[#416](https://github.com/kantord/tauler/issues/416).
:::

## Why it is shaped like that

**The top inset is usually not the menu bar.** On a notched Mac it is the camera housing,
and it is reserved whether the menu bar is hidden or not — auto-hiding buys you almost
nothing there. `gaps.outer.top` stays `0` because the inset is already outside
`visibleFrame`; a value there is added to it and widens the top gap by that much.

**The left reservation subtracts the rail's padding.** The rail has no background of its
own, so it appears to end where the pills end rather than at its true edge. Reserving the
full width would read as a wider margin on the left than on the other three sides.

**The rail is never tiled, and needs no rule to make that true.** AeroSpace decides what to
manage from the window itself — it wants a close, fullscreen, zoom or minimize button, or a
standard accessibility subrole. Tauler runs as an *accessory* application with no Dock icon,
so AeroSpace never sees its windows and never moves them. An `[[on-window-detected]]` rule
with `layout floating` looks like the fix and is not: floating windows still belong to a
workspace, and still vanish when you leave it.

**The rail cannot cover a visible menu bar.** Even a panel with `above` sits at the floating
window level (3); the menu bar sits at 24.

## Workspace data

`tauler-aerospace` writes one JSON line whenever anything changes:

```json
{"workspaces": [
  {"name": "1", "focused": true, "visible": true, "urgent": false,
   "focused_windows": ["Claude", "Downloads"], "apps": ["Claude", "Finder"]}
]}
```

Field names match [`tauler-i3`](/docs/data/tauler-i3/)'s, so
a workspace strip written for i3 renders unchanged. One field is ordered differently: `focused_windows` follows AeroSpace's window list, not i3's focus order, so its first title is not the last focused window. Three more differences: `urgent` is always
`false` (AeroSpace has no urgency hint), `visible` is extra — true for the workspace shown
on each monitor — and `apps` is extra — the app names on that workspace, deduplicated,
since per-workspace app icons are the usual AeroSpace bar idiom.

The list differs too. It holds every workspace AeroSpace knows, empty ones and those on other
monitors included, so filter it before you draw it. The example keeps the occupied ones and
the focused one: `workspaces.filter((w) => w.focused || w.focused_windows.length)`.

Switching is an event, dispatched by a click:

```jsx
const [state, aero] = useService("~/.cargo/bin/tauler-aerospace");

<div on_click={[aero.switchWorkspace({ workspace: ws.name })]}>…</div>
```

See [Offload state to an external program](/docs/data/services/) for how a layout reads a
program and dispatches to it.

## Making it look like one application

The example paints a full-screen `<wallpaper>`, then paints *the same gradient* inside the
rail, offset so the two line up. With no border and no plate, the pills appear to sit
straight on the desktop and the tiled windows read as the main pane of a single app.

![The same desktop with a single browser window showing Hacker News, the rail unchanged on
the left](../../src/assets/macos-browser.png)

The offset is necessary rather than clever: the macOS backend presents opaque pixels, so a
panel cannot truly be transparent. Painting the wallpaper it would have shown through is
exact for a gradient, because the same declaration produces the same pixels.

```jsx
function Backdrop({ x, y }) {
  return (
    <div style={{
      position: "absolute", left: -x, top: -y,
      width: ctx.screen_width, height: ctx.screen_height,
      backgroundImage: GRADIENT,
    }} />
  );
}
```

A wide gradient crosses few enough levels per channel that 8-bit output bands visibly. The
example fights that three ways: two 1px hatches at odd angles under 2% alpha, radial glows
whose bands run across the linear ramp's, and a ramp that travels in hue as well as
brightness.

## Reporting problems

Please do — with your AeroSpace version (`aerospace --version`), your `aerospace.toml`, and
your layout file. [Issues](https://github.com/kantord/tauler/issues).
