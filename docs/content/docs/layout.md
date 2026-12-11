---
title: Screen layout
description: Placing panels on a screen, and reserving the space they occupy.
---

A `<panel>` is a window at a position. On X11 and macOS, nothing about creating one tells
the window manager to keep other windows out of the way — that is a separate, and
surprisingly awkward, problem. This page is about X11 and i3. On Wayland an anchored panel
reserves its own space, so most of what follows does not apply; see
[Backends](/docs/backends/).

## Why reserving space is not automatic

The usual mechanism is `_NET_WM_STRUT_PARTIAL`: a window declares "I occupy 300px of the
left edge" and the window manager tiles around it. Tauler cannot use it, for two
independent reasons.

Panels are **override-redirect** windows. That tells X11 the window manager should not
manage them at all — no moving, no resizing, no decorating. Tauler needs that, because it
places panels itself, per-screen and DPR-aware. But i3 skips such a window entirely, so it
never reads its struts.

And i3 would not honour them anyway. It recognises only `W_DOCK_TOP` and `W_DOCK_BOTTOM`
(`include/data.h`), and classifies a dock by its top or bottom strut, falling back to the
window's position when neither or both are set (`src/manage.c`; i3 4.25).
There is no left or right dock. A full-height sidebar — the most common panel there is —
cannot reserve space this way even in principle.

So on i3, space is reserved by **telling i3 directly**, via its gaps. That is a decision
you make, not something Tauler can infer from a panel's size.

## `<I3Layout>`

Writing the sizes twice — once as panel geometry, once as gaps — is easy to get wrong and
hard to notice, because a stale gap just leaves dead space or lets windows slide under a
panel. `<I3Layout>` derives one from the other:

```jsx
<I3Layout module="~/.cargo/bin/tauler-i3">
  <Panel id="sidebar"   anchor="left"   size={272}>…</Panel>
  <Panel id="topbar"    anchor="top"    size={26}>…</Panel>
  <Panel id="bottombar" anchor="bottom" size={26}>…</Panel>
</I3Layout>
```

Each `<Panel>` takes `size` pixels off one edge of whatever rectangle is left, then the
next panel sees the smaller one. The four running totals become the gaps handed to i3.
There is no second place to keep in sync.

### Order is the API

Declaration order decides who owns each corner:

```jsx
<Panel id="sidebar" anchor="left" size={300}>…</Panel>
<Panel id="topbar"  anchor="top"  size={50}>…</Panel>
```

Here the sidebar is full height, and the top panel starts 300px in — it spans the space
*beside* the sidebar. Swap the two lines and the top panel spans the full width instead,
with the sidebar starting 50px down. Neither is more correct; pick the corner you want.

Panels can stack on the same edge. A second `anchor="left"` sits beside the first, and
below any top panel declared before it — which is how you get a sidebar that starts under a
top panel rather than beside it.

### Props

| prop | description |
|---|---|
| `id` | surface id, as on `<panel>` |
| `anchor` | `"left"`, `"right"`, `"top"` or `"bottom"`. Anything else reserves nothing |
| `size` | thickness along the anchored axis, in logical pixels. The other axis fills what is left |
| `output` | RandR output name, e.g. `"DP-2"`. Omit for the primary screen. Lengths are still worked out from the primary screen's size, so on a screen of a different size the panel will not fit its edge |

`<I3Layout>` itself takes one prop, `module`: the binary to send the computed gaps to,
normally `tauler-i3`. Omit it and `<I3Layout>` becomes pure geometry, registering nothing —
useful on an X11 window manager that reserves space by other means. On Wayland, set `anchor` on `<panel>` instead.

## `<Workspaces>`

`<Panel>` needs its thickness stated as a `size`. `<Workspaces>` is for the opposite
case: a frame around the workspace area — the space i3 tiles real windows into — whose
thickness is whatever a wrapper's own CSS already says, not a number restated beside it.

```jsx
<I3Layout module="~/.cargo/bin/tauler-i3">
  <Panel id="sidebar" anchor="left" size={272}>…</Panel>
  <Workspaces>
    {(Contents) => (
      <div class="w-full h-full p-3 bg-accent">
        <Contents class="w-full h-full rounded-lg bg-background" />
      </div>
    )}
  </Workspaces>
</I3Layout>
```

Design one wrapper as if it fully surrounded the workspace area — border, padding,
rounded corners, whatever a frame needs — with `<Contents/>` marking where that area is.
`<Contents/>` is a real, ordinary `<div>`, and it is painted. The frame sits behind real
windows, so a tiled window always covers it, but its background shows through the gaps
between windows and on an empty workspace.
`<Workspaces>` renders the wrapper once to find out where `<Contents/>` actually landed,
then shows the whole wrapper as one `<panel>` and reserves a gap on every edge
`<Contents/>` doesn't already touch: a `p-3` wrapper reserves a 12px gap on every side; a
wrapper with no border at all reserves nothing, though its panel still shows behind the
windows.

Because the whole wrapper is one panel, a rounded corner or a shadow that spans two edges
paints as one continuous design.

Usable once, as the last child of `<I3Layout>` — it takes whatever rectangle is left
after every `<Panel>`, the same way an unanchored `<Panel>` would, and also reserves the
frame's edges so i3 tiles windows inside it. A repeated or misplaced `<Workspaces>`
does not crash anything: only the last one declared is used. Unlike an unknown `<Panel>`
anchor, which is silent, it also logs a warning in Tauler's own log, since this one is a
constraint rather than a typo tolerance.

## Doing it by hand

`<I3Layout>` is a convenience over `tauler-i3`'s `gaps` setting, which remains available:

```jsx
const [i3, dispatch] = useService("~/.cargo/bin/tauler-i3", {
  gaps: { left: 272, right: 60, top: 26, bottom: 26 },
});
```

Reach for this when your arrangement is not a stack of edges — a gap that does not
correspond to any panel, say. An omitted side reserves nothing.

## Gaps only reach the focused workspace

i3 has no "set this gap on every workspace on this screen" command. Its `gaps`
command targets either every workspace on every screen (`all`) or only the one
focused *right now* (`current`), and Tauler uses `current`. So when the gaps change (a screen is plugged in, a
layout reloads, Tauler restarts), only the currently-focused workspace is
corrected immediately.

A workspace that was not focused at that moment keeps its old gaps — dead
space, or windows sliding under a panel — until it is next focused. Focusing
it then applies the correct gaps and i3 visibly resizes the tiled windows to
fit: a real, one-time resize flash, not a glitch to work around.

If you want a specific workspace's gaps correct from the moment it is
created, without waiting on a focus event, set it once with i3's own static
config directive instead:

```
workspace 3 gaps left 272
```

That reserves space immediately, with no round-trip through Tauler or i3's
IPC at all. Name the edge — `top`, `bottom`, `left` or `right`. `inner` spaces windows
apart and pads every edge by the same amount, so it cannot reserve one side.

## A note on units

Every length here is a **logical** pixel, the same unit as `width` and `height` on a
`<panel>`, and the values reach i3 unconverted.

That is not an oversight. i3's `cmd_gaps` begins with `logical_px(atoi(value))`, and
`logical_px` is `ceil(dpi/96 × value)` when dpi/96 is 1.25 or more (120 DPI and up) and the identity below
(`libi3/dpi.c`). i3's gap unit *is* the logical pixel, so scaling on the way in would only
have to be undone on the way out — with different rounding. There is no physical-pixel
path: i3's grammar accepts a trailing `px` keyword, but it is discarded, and `cmd_gaps`
has no unit parameter.
