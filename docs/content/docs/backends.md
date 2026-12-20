---
title: Run your layout on X11, Wayland or macOS
description: How panels, wallpapers, scaling and reserved space behave on X11, Wayland and macOS.
---

You want one layout file to work on X11, Wayland or macOS. Tauler draws the same layout on
every backend. What differs is how a panel becomes a window, which `<wallpaper>` works,
whether anything keeps other windows out of a panel's way, and where the scale comes from.
[Running Tauler](/docs/running/#which-display-server-it-uses) says how the backend is
picked.

| | X11 | Wayland | macOS |
|---|---|---|---|
| Panel is | an unmanaged window | a layer-shell surface | a window |
| `<wallpaper>` | painted into the root background | a background-layer surface | a window below all others |
| Anchored panel reserves space | no | yes | no |
| Scale comes from | `Xft.dpi`, or the screen's physical size for a panel with `output` | the compositor | the primary screen's scale factor |
| Primary screen | the RandR primary; else the screen at the origin; else the first name in alphabetical order | the leftmost screen; of several at the same position, the topmost | macOS's primary screen |

**An unknown `output` removes the panel.** On every backend, a panel or wallpaper whose
`output` matches no screen is removed without an error.

## Run on X11 [#x11]

**Panels are unmanaged windows.** The window manager does not move, decorate or tile them,
so a panel sits exactly where the layout puts it. It also means a panel does not appear in
`i3-msg -t get_tree`; only the X server knows where it is.

**`above` picks the stacking.** A panel with `above` is raised over other windows when Tauler
creates it. Without it, the panel is lowered beneath them. Tauler does not restack the panel
afterwards. A window raised later can cover a panel with `above`.

**Screens are RandR outputs.** The `output` prop takes the name RandR gives (`DP-2`). Omit it
for the primary screen. RandR reports no primary on a bare X server such as Xvfb; the table
above gives the fallback. Tauler follows screen changes while it runs.

**A panel with `output` uses that screen's density; everything else uses `Xft.dpi`.** The
context scale is the DPI divided by 96. It applies to a panel without an `output` prop, and
to `ctx.screen_width` and `ctx.screen_height`, which are in logical pixels at that scale.
Tauler reads the DPI from `Xft.dpi` in the X resources; without it, from the screen's
physical height; without that, it uses 96. A panel with an `output` prop instead takes its
density from the physical size RandR reports for that screen, so `Xft.dpi` does not affect
it. Tauler recomputes both when screens change.

**On a mixed-DPI setup, the two can disagree.** A panel with `output` renders at that
screen's real density. If its declared size comes from `ctx.screen_width` arithmetic, that
size follows `Xft.dpi`.

**Reserving space is your decision.** An unmanaged window cannot ask the window manager to
keep clear of it. On X11 an `anchor` places a panel and never reserves anything. On i3,
`<I3Layout>` with `tauler-i3` as its `module` tells i3 the gaps to leave. See
[Screen layout](/docs/layout/).

**The wallpaper is the root window's background.** A `<wallpaper>` is painted into the root
pixmap, each one inside the rectangle of its own screen. Tauler publishes the pixmap through
`_XROOTPMAP_ID` and `ESETROOT_PMAP_ID`, the way `feh` does, so programs that read the root
background can find it.

## Run on Wayland

**Panels are layer-shell surfaces.** Your compositor must support the layer-shell protocol.

**`above` picks the layer.** A panel with `above` goes on the top layer. Without it, the
panel goes on the bottom layer.

**An anchored panel reserves space.** On Wayland, a panel with an `anchor` asks the
compositor to keep other windows clear of it: its `width` for `left` and `right`, its
`height` for `top` and `bottom`. A panel without an `anchor` reserves nothing. A layout
written for X11 and i3, where `anchor` alone leaves windows free to tile underneath, pushes
windows aside on Wayland, even with no `<I3Layout>`.

**The compositor places the panel.** `x` and `y` do not apply on Wayland, with or without an
`anchor`.

**An anchored panel fills its edge.** A `left` or `right` panel spans the height of the
screen, and a `top` or `bottom` panel spans the width, less any space other panels reserve.
The compositor decides that length. Tauler still draws the panel at the length the layout
sets. Make the two match.

**`output` picks the screen.** Give the name the compositor uses for it, such as `DP-1`
(`swaymsg -t get_outputs` lists them on Sway). Omit it for the primary screen.

**Scale comes from the compositor.** `ctx.screen_width`, `ctx.screen_height` and the implicit
scale come from the primary screen, whichever screen shows the panel. A panel with an
`output` of its own uses that screen's scale. Tauler computes a scale by dividing the
screen's physical width by its logical width. If the compositor gives no logical size, it
uses the screen's integer scale. `Xft.dpi` plays no part.

**`<wallpaper>` is a background-layer surface.** It covers the whole screen and never makes
room for, or moves out of the way of, other surfaces. It appears on the screen its `output`
prop names, so with several screens give each one its own `<wallpaper>`. A fractional screen
scale is exact when the compositor implements `wp_viewporter` (Sway, Hyprland and river
do). Without it, the wallpaper's pixel scale is rounded to a whole number.

## Run on macOS

See [macOS](/docs/macos/). It is experimental, and that page covers install, the one manual
measurement, and what to expect.

**Only the primary screen exists.** Tauler places panels and wallpapers on the primary
screen (the primary display, in macOS terms). `ctx.output`, `ctx.screen_width` and
`ctx.screen_height` describe it. An `output` that does not match `ctx.output` removes the
panel or wallpaper without an error. There is no way to target a second screen yet.

## See the wallpaper through a panel

A panel gets the wallpaper behind it through `tauler:root-bg`, described in
[the layout file](/docs/layout-file/#seeing-through-a-panel). Only Tauler's own `<wallpaper>`
feeds it. A wallpaper set by `feh` or any other program is not visible to it, even on X11,
where that program paints the same root background Tauler would. A panel then has nothing
behind it to blur.
