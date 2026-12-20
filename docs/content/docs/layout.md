---
title: Keep i3 from tiling windows under your panels
description: Placing panels on a screen with I3Layout, and reserving the space they occupy on i3.
---

You have panels on X11 and i3, and you want i3 to tile windows beside them, not under
them. Wrap the panels in `<I3Layout>`. It places each panel and sends the space they take
to i3 as **gaps**, so you state each size once. On Wayland an anchored panel reserves its
own space; see [Backends](/docs/backends/).

```jsx
<I3Layout module="~/.cargo/bin/tauler-i3">
  <Panel id="sidebar"   anchor="left"   size={272}>…</Panel>
  <Panel id="topbar"    anchor="top"    size={26}>…</Panel>
  <Panel id="bottombar" anchor="bottom" size={26}>…</Panel>
</I3Layout>
```

## Wrap your panels in `<I3Layout>` [#i3layout]

`<Panel>` is a child of `<I3Layout>`. It takes a `size` and creates a `<panel>` for you.
Each `<Panel>` takes `size` pixels off one edge of whatever rectangle is left. The next
panel then sees the smaller rectangle. The four running totals become the gaps handed to
i3, so there is no second place to keep in sync.

Without `<I3Layout>` you write each size twice: once as panel geometry, once as a gap.
That is easy to get wrong and hard to notice. A stale gap just leaves dead space, or lets
windows slide under a panel.

### Choose who owns each corner

Declaration order decides who owns each corner:

```jsx
<Panel id="sidebar" anchor="left" size={300}>…</Panel>
<Panel id="topbar"  anchor="top"  size={50}>…</Panel>
```

Here the sidebar is full height, and the top panel starts 300px in. It spans the space
*beside* the sidebar. Swap the two lines and the top panel spans the full width instead,
with the sidebar starting 50px down. Neither is more correct; pick the corner you want.

Panels can stack on the same edge. A second `anchor="left"` sits beside the first, and
below any top panel declared before it. That is how you get a sidebar that starts under a
top panel rather than beside it.

### Set the props

| prop | description |
|---|---|
| `id` | surface id, as on `<panel>` |
| `anchor` | `"left"`, `"right"`, `"top"` or `"bottom"`. Anything else reserves nothing, with no warning |
| `size` | thickness along the anchored axis, in logical pixels. The other axis fills what is left |
| `output` | RandR output name, e.g. `"DP-2"`. Omit for the primary screen |

**Lengths are computed from the primary screen's size.** This holds even with `output`
set. On a screen of a different size, the panel will not fit its edge.

Every length is a logical pixel, the same unit as `width` and `height` on a `<panel>`.
Tauler sends it to i3 unconverted, and i3 applies its own scaling. See
[Let i3 scale the lengths](#a-note-on-units).

`<I3Layout>` itself takes one prop, `module`: the binary to send the computed gaps to,
normally `tauler-i3`. Omit it and `<I3Layout>` becomes pure geometry, registering nothing.
That is useful on an X11 window manager that reserves space by other means. On Wayland,
set `anchor` on `<panel>` instead.

## Frame the workspace area with `<Workspaces>`

`<Panel>` needs its thickness stated as a `size`. `<Workspaces>` is for the opposite
case: a frame around the workspace area, the space i3 tiles real windows into. Its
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

Design one wrapper as if it fully surrounded the workspace area: border, padding, rounded
corners, whatever a frame needs. `<Contents/>` marks where that area is.

**`<Contents/>` is painted.** It is a real, ordinary `<div>`. The frame sits behind real
windows, so a tiled window always covers it. Its background shows through the gaps
between windows and on an empty workspace.

`<Workspaces>` renders the wrapper once to find out where `<Contents/>` actually landed.
It then shows the whole wrapper as one `<panel>`. It reserves a gap on every edge that
`<Contents/>` does not already touch. A `p-3` wrapper reserves a 12px gap on every side.
A wrapper whose `<Contents/>` fills it edge to edge reserves nothing, though its panel
still shows behind the windows.

Because the whole wrapper is one panel, a rounded corner or a shadow that spans two edges
paints as one continuous design.

**Use one `<Workspaces>`, as the last child of `<I3Layout>`.** It takes whatever
rectangle is left after every `<Panel>`, the same way an unanchored `<Panel>` would. It
also reserves the frame's edges, so i3 tiles windows inside it. A repeated or misplaced
`<Workspaces>` does not crash anything: only the last one declared is used. Tauler also
logs a warning in its own log.

## Set the gaps by hand [#doing-it-by-hand]

`<I3Layout>` is a convenience over `tauler-i3`'s `gaps` setting, which remains available:

```jsx
const [i3, dispatch] = useService("~/.cargo/bin/tauler-i3", {
  gaps: { left: 272, right: 60, top: 26, bottom: 26 },
});
```

Reach for this when your arrangement is not a stack of edges, such as a gap that does not
correspond to any panel. An omitted side reserves nothing.

## Expect new gaps on the focused workspace only [#gaps-only-reach-the-focused-workspace]

**When the gaps change, only the focused workspace is corrected immediately.** The gaps
change when a screen is plugged in, a layout reloads, or Tauler restarts. i3 has no
"set this gap on every workspace on this screen" command. Its `gaps` command targets
either every workspace on every screen (`all`) or only the one focused *right now*
(`current`). Tauler uses `current`.

A workspace that was not focused at that moment keeps its old gaps until it is next
focused. Until then it shows dead space, or windows slide under a panel. Focusing it
applies the correct gaps, and i3 visibly resizes the tiled windows to fit. This is a
real, one-time resize flash, not a glitch to work around.

To have a workspace's gaps correct from the moment it is created, without waiting on a
focus event, set them once with i3's own static config directive:

```
workspace 3 gaps left 272
```

That reserves space immediately, with no round-trip through Tauler or i3's IPC at all.
Name the edge: `top`, `bottom`, `left` or `right`. Do not use `inner` here. It spaces
windows apart and pads every edge by the same amount, so it cannot reserve one side.

## Let i3 scale the lengths [#a-note-on-units]

**Every length here is a logical pixel, and it reaches i3 unconverted.** That is the same
unit as `width` and `height` on a `<panel>`.

i3's gap unit *is* the logical pixel, and i3 scales it itself. When its DPI divided by 96
is 1.25 or more (120 DPI and up), i3 multiplies each gap by that factor and rounds up.
Below that, it uses the value as it is. Scaling the value first would scale it twice.

There is no way to give i3 a gap in physical pixels. i3's grammar accepts a trailing `px`
keyword, but it is discarded, and the `gaps` command has no unit parameter.

## Know why i3 needs gaps, not struts

A `<panel>` is a window at a position. On X11 and macOS, nothing about creating one tells
the window manager to keep other windows clear of it. On i3, space is reserved by telling
i3 directly, through its gaps. That is a decision you make, not something Tauler can infer
from a panel's size.

The usual mechanism is `_NET_WM_STRUT_PARTIAL`: a window declares "I occupy 300px of the
left edge", and the window manager tiles around it. Tauler cannot use it, for two
independent reasons.

**Panels are override-redirect windows.** That tells X11 the window manager should not
manage them at all: no moving, no resizing, no decorating. Tauler needs that, because it
places panels itself, per screen and DPR-aware. But i3 skips such a window entirely, so
it never reads its struts.

**i3 would not honour struts anyway.** As of i3 4.25 it recognises only top and bottom
docks. It classifies a dock by its top or bottom strut, and falls back to the window's
position when neither or both are set. There is no left or right dock. A full-height
sidebar cannot reserve space this way even in principle.
