---
title: The layout file
description: The shape of a layout file, the nodes it can contain, and the props each one takes.
---

Your layout is one file at `~/.config/tauler/layout.op.mdx`. It is an ES module, and its
**default export is the render function**:

```jsx
export default function render() {
  return (
    <root>
      <panel id="sidebar" anchor="left" width={272} height={ctx.screen_height}>
        <div class="flex flex-col h-full w-full px-4 py-4">
          <span class="text-[18px] text-foreground">hello</span>
        </div>
      </panel>
    </root>
  );
}
```

A file that ends in a bare `<root>` expression instead of exporting a function will not
load — it fails with an error about converting `undefined` into a function.

The file is watched and hot-reloaded. On reload every subprocess is restarted and all
stream values are cleared, so a reload is a cold start, not a refresh. A
[store](/docs/data/shared-stores/) keeps its value, as long as the new layout still
declares it under the same name in the same file. A store you rename, move to another
file, or drop loses its value. A [local store](/docs/data/local-stores/) whose component
is only written once a stream has a value also starts over: the first run after a reload
has no stream values.

Components are plain JS functions that take props and return a tree. There is nothing to
register: JSX handles `<Card />` as a function call already.

Every file your layout loads, the layout file and everything it imports, can read where it
lives: `import.meta.dirname` (its directory), `import.meta.filename` (its absolute path)
and `import.meta.url` (the same path as a `file://` URL). They are plain strings and
open nothing. In a browser preview there is no file on disk: `dirname` and `filename`
are `undefined`, and `url` is the address the browser loaded the file from.
[Packages](/docs/packages/#shipping-a-program-with-a-package) use them to run a program
they ship.

Theme and font choice live in a YAML frontmatter block at the top of the file:

```jsx
---
theme:
  name: tokyonight-night
fonts:
  primary: JetBrains Mono
---
import DateTimeCard from './components/DateTimeCard.jsx';

export default function render() {
  return (
    <root>
      ...
    </root>
  );
}
```

Everything about *what* Tauler draws lives in the layout file's body, never its
frontmatter — the same distinction a `layout.jsx` vs `config.yaml` split used to make
across two files now lives inside one.

A `layout.op.mdx` with no frontmatter block at all is valid — it just means the shipped
defaults for theme and fonts apply, the same as an absent `config.yaml` always meant. The
theme choices are on the [Themes](/docs/themes/) page.

Despite the extension, nothing here parses markdown into content — everything after the
closing `---` line is ordinary JSX, passed through exactly as written. A bare heading or
paragraph at flow position is not valid JavaScript, and Tauler does not report it as a
syntax error: the layout fails to load with an error about converting `undefined` into a
function or an error that a word is not defined, or the text is silently dropped. Markdown syntax is only
safe inside a comment, where it's just text nobody renders. You can still *write* it in
markdown format there, for a person reading the file — headings, bold, lists all work as
markdown once you're reading the comment as markdown, Tauler just never converts it to
HTML:

```jsx
/*
# Sidebar

Workspace list on top, status cards below.
*/
```

**Legacy path:** `~/.config/tauler/layout.jsx` plus a sibling `~/.config/tauler/config.yaml`
still works, and is checked when `layout.op.mdx` doesn't exist. New setups should use
`layout.op.mdx`.

## `ctx`

`ctx` is a global object Tauler sets when it loads the layout. Treat it as read-only. When
the primary screen, its size or the DPI changes, Tauler runs the whole layout file again
with the new `ctx`, so a value computed from `ctx` outside `render` is up to date too. Stream
values and stores are kept. On X11, a new `Xft.dpi` on its own is not noticed: Tauler reads
it again when a screen changes.

| field | description |
|---|---|
| `ctx.screen_width` | primary screen width in logical pixels |
| `ctx.screen_height` | primary screen height in logical pixels |
| `ctx.output` | the name of the primary screen; always `"wayland"` on Wayland |
| `ctx.dpi` | display DPI; always 96 on Wayland |
| `ctx.theme` | the active theme: `{ name, mode, colors }` — see [Colours as values](/docs/themes/#colours-as-values), and `themeColor` for a colour at an alpha |

On X11, for every screen that is switched on, not only the primary one, read
[`tauler:outputs`](/docs/data/built-in-streams/). [Backends](/docs/backends/) says where
each display server takes these values from.

## Nodes

Layout nodes describe content and get rasterized. **They are HTML elements** — `div`,
`span`, `p`, `img` — and text is any string or number you write in the tree:

```jsx
<div class="flex flex-col px-3 py-2">
  <span class="text-[10px] text-muted-foreground">CPU</span>
  <span class="text-[14px] text-foreground">{load}%</span>
</div>
```

[Elements and styling](/docs/elements/) covers which tags exist, what each one's
default styling is, and how `class` and `style` apply.

Shell nodes describe structure and never reach the rasterizer. Apart from the long-hand
`<surface>` spelling below, they are the only lowercase tags a desktop layout uses that
are not HTML:

| node | description |
|---|---|
| `root` | mandatory top-level node; contains `panel` and `wallpaper` nodes |
| `panel` | one desktop surface — an X11 window, a Wayland layer surface or a macOS window |
| `wallpaper` | paints its content into the desktop background of one screen |

Both surface kinds take the same content. A wallpaper has no geometry props, and it
sits behind every window as the desktop background. Each draws only its first child and drops the rest, so wrap the content in one
element. `<surface type="panel">` and `<surface type="wallpaper">` are accepted long-hand
spellings. A bare `<surface>` names no kind and is a parse error.

## `<panel>` props

| prop | type | description |
|---|---|---|
| `id` | string | surface id; **required** — without it the whole root fails to parse |
| `anchor` | `"left" \| "right" \| "top" \| "bottom"` | stick to this screen edge; omit for a free-floating panel |
| `width` | number | width in logical pixels, a whole number; **required** |
| `height` | number | height in logical pixels, a whole number; **required** |
| `x` | number | x position, ignored when `anchor` is set and on Wayland |
| `y` | number | y position, ignored when `anchor` is set and on Wayland |
| `above` | boolean | stack above other windows, for overlays like notifications |
| `output` | string | X11: RandR output name, e.g. `"DP-2"`; omit for the primary screen. Wayland: the compositor's screen name; omit for the primary screen, the leftmost one. macOS: Tauler sees only the primary display, and a name other than `ctx.output` removes the panel. See [Backends](/docs/backends/) |

`anchor` *places* a panel. Whether it also reserves space depends on the display server:

- **X11:** no. A window manager will happily tile other windows over it. Reserving space
  is a separate decision; on i3, `<I3Layout>` makes it. See [Screen layout](/docs/layout/).
- **Wayland:** yes. The compositor keeps other windows clear of an anchored panel.
- **macOS:** no. Reserve space in AeroSpace's own configuration; see [macOS](/docs/macos/).

[Backends](/docs/backends/) has the details for each.

## `<wallpaper>` props

| prop | type | description |
|---|---|---|
| `id` | string | surface id; **required** — without it the whole root fails to parse |
| `output` | string | X11: RandR output name, e.g. `"DP-2"`; omit for the primary screen. Wayland: the compositor's screen name; omit for the primary screen, the leftmost one. macOS: only the primary display; any other name removes the wallpaper |

A wallpaper has no geometry props. It takes the size of its screen, and its subtree is
laid out against those dimensions. It reserves nothing. On X11 it is pixels painted into the root
background. On Linux it takes no clicks. On macOS it is a window pinned below all others,
so a click on it does reach its handlers.

```jsx
<root>
  <wallpaper id="desktop" output="DP-2">
    <div class="flex w-full h-full items-end justify-end p-12"
         style={{ backgroundImage: "linear-gradient(160deg, #0b1020, #1c2b4a)" }}>
      <span class="text-[28px] text-white opacity-30">{time}</span>
    </div>
  </wallpaper>
</root>
```

Everything a wallpaper does is ordinary layout. Scaling or cropping a photo is `<img>`
plus `object-fit`; a solid colour or gradient is a `<div>` with a background. There
is no wallpaper-specific fitting, tiling or colour handling.

**An `<img>` file must be a PNG, JPEG, WebP, GIF or SVG.** Any other format decodes to
nothing — and a file that cannot be decoded is indistinguishable from one that is not
there, so the symptom is an `<img>` that draws nothing, with nothing in the log.

Wallpapers work on X11, macOS and Wayland. On Wayland the wallpaper is a surface on the
compositor's background layer, so the compositor must implement `wlr-layer-shell` (Sway,
Hyprland and river do). It lands on the screen its `output` prop names; a name that no screen has removes it without an error. A fractional pixel
scale is exact when the compositor has `wp_viewporter` (Sway, Hyprland and river do);
otherwise it is rounded to a whole number, and the wallpaper comes out too small or too large for its screen instead of covering it exactly. See [Backends](/docs/backends/).

## Seeing through a panel

Each panel is rasterized into its own buffer, so there is nothing behind it to show
through — a translucent background paints onto nothing. To give it something, Tauler binds
the slice of wallpaper that panel covers as an image named `tauler:root-bg`, for the
duration of one render. The `tauler:` scheme marks it as a resource Tauler binds rather
than a file to read, so no file on disk can shadow it (see
[Streams Tauler provides](/docs/data/built-in-streams/#names-that-start-with-tauler)):

```jsx
<panel id="sidebar" anchor="left" width={272} height={ctx.screen_height}>
  <div style={{ position: "relative", width: "100%", height: "100%" }}>
    <img src="tauler:root-bg" style={{ position: "absolute", top: 0, left: 0,
                                       width: "100%", height: "100%" }} />
    <div class="h-full w-full p-2" style={{ position: "relative" }}>
      <div class="h-full w-full rounded-2xl"
           style={{ backgroundColor: "rgba(20,20,24,0.55)" }}>
        …
      </div>
    </div>
  </div>
</panel>
```

Two things about that snippet are load-bearing:

**Use an `<img>` node, not `backgroundImage: url(tauler:root-bg)`.** Both work, but the
background-image path has been much slower on a full-height panel.

**Keep the overlaying content `position: relative`, not `absolute`.** Relative content
placed after the image paints above it, and the image stays the only absolutely-positioned sibling:
older versions of Tauler blanked the whole subtree when two or more siblings were absolutely positioned.

The pixels come from Tauler's own `<wallpaper>` node, matched by screen. A wallpaper set
by another program — `feh`, `xwallpaper` — is not visible here. A panel on a screen with
no `<wallpaper>` gets no wallpaper behind it at all, rather than borrowing its neighbour's.
