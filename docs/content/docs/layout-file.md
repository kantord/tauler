---
title: Write your layout file
description: The shape of a layout file, the nodes it can contain, and the props each one takes.
---

You want to tell Tauler what to draw. You write it in one file,
`~/.config/tauler/layout.op.mdx`. It is an ES module, and its **default export is the
render function**. The function returns a `<root>` that holds your panels and wallpapers:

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

## Export a render function

Export the render function as the file's default export. **A bare `<root>` does not
load.** A file that ends in a bare `<root>` expression instead of exporting a function
fails with an error about converting `undefined` into a function.

Components are plain JS functions that take props and return a tree. There is nothing to
register: JSX handles `<Card />` as a function call already.

## Set the theme and fonts in the frontmatter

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

Everything about *what* Tauler draws lives in the body of the file, never in its
frontmatter. A `layout.jsx` and `config.yaml` used to make the same split across two
files; it now lives inside one.

A `layout.op.mdx` with no frontmatter block at all is valid. The shipped defaults for
theme and fonts then apply, the same as an absent `config.yaml` always meant. The theme
choices are on the [Themes](/docs/themes/) page.

**`memory.frame_cache_mb` limits the memory Tauler uses to keep recently drawn panels.**
A panel that returns to an earlier look is then shown without being drawn again:

```yaml
memory:
  frame_cache_mb: 64
```

The value is a whole number of megabytes. The default is 16, and 0 turns it off. Raise it
if large panels switch back and forth between a few looks.

**The legacy path still works.** Tauler checks `~/.config/tauler/layout.jsx` plus a
sibling `~/.config/tauler/config.yaml` when `layout.op.mdx` doesn't exist. New setups
should use `layout.op.mdx`.

## Write prose only in comments

**Everything after the closing `---` line is JSX. Put prose in a comment.** Despite the
extension, nothing here parses markdown into content. The body is passed through exactly
as written.

A bare heading or paragraph at flow position is not valid JavaScript, and Tauler does
not report it as a syntax error. Instead, one of these happens:

- the layout fails to load with an error about converting `undefined` into a function;
- the layout fails to load with an error that a word is not defined;
- the text is silently dropped.

Markdown syntax is only safe inside a comment, where nothing renders it. You can still
write markdown there for a person reading the file. Tauler never converts it to HTML:

```jsx
/*
# Sidebar

Workspace list on top, status cards below.
*/
```

## Read the screen and theme from `ctx` [#ctx]

`ctx` is a global object Tauler sets when it loads the layout. Treat it as read-only.

| field | description |
|---|---|
| `ctx.screen_width` | primary screen width in logical pixels |
| `ctx.screen_height` | primary screen height in logical pixels |
| `ctx.output` | the name of the primary screen; always `"wayland"` on Wayland |
| `ctx.dpi` | display DPI; always 96 on Wayland |
| `ctx.theme` | the active theme: `{ name, mode, colors }` — see [Colours as values](/docs/themes/#colours-as-values), and `themeColor` for a colour at an alpha |

- **`ctx` follows the screen.** When the primary screen, its size or the DPI changes,
  Tauler runs the whole layout file again with the new `ctx`. A value computed from `ctx`
  outside `render` is up to date too. Stream values and stores are kept.
- **On X11, a new `Xft.dpi` on its own is not noticed.** Tauler reads it again when a
  screen changes.

On X11, read [`tauler:outputs`](/docs/data/built-in-streams/) for every screen that is
switched on, not only the primary one. [Backends](/docs/backends/) says where each
display server takes these values from.

## Build the tree from nodes [#nodes]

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

**An `<img>` file must be a PNG, JPEG, WebP, GIF or SVG.** A file in any
other format, or one that is not there, draws nothing. Tauler logs a warning that says
which of the two happened.

Shell nodes describe structure and never reach the rasterizer. Apart from the long-hand
`<surface>` spelling below, they are the only lowercase tags a desktop layout uses that
are not HTML:

| node | description |
|---|---|
| `root` | mandatory top-level node; contains `panel` and `wallpaper` nodes |
| `panel` | one desktop surface — an X11 window, a Wayland layer surface or a macOS window |
| `wallpaper` | paints its content into the desktop background of one screen |

Both surface kinds take the same content. **Each draws only its first child.** It drops
the rest, so wrap the content in one element.

`<surface type="panel">` and `<surface type="wallpaper">` are accepted long-hand
spellings. A bare `<surface>` names no kind and is a parse error.

## Size and place a panel [#panel-props]

| prop | type | description |
|---|---|---|
| `id` | string | surface id; **required** — without it the whole root fails to parse |
| `anchor` | `"left" \| "right" \| "top" \| "bottom"` | stick to this screen edge; omit for a free-floating panel |
| `width` | number | width in logical pixels, a whole number; **required** |
| `height` | number | height in logical pixels, a whole number; **required** |
| `x` | number | x position, ignored when `anchor` is set and on Wayland |
| `y` | number | y position, ignored when `anchor` is set and on Wayland |
| `above` | boolean | stack above other windows, for overlays like notifications |
| `output` | string | the screen to place it on; omit for the primary screen. See [Pick a screen with `output`](#pick-a-screen-with-output) |

`anchor` *places* a panel. Only on Wayland does it also reserve space; the compositor
keeps other windows clear of an anchored panel. On X11, reserving space is a separate
decision, and on i3 `<I3Layout>` makes it (see [Screen layout](/docs/layout/)). On
macOS, reserve space in AeroSpace's own configuration (see [macOS](/docs/macos/)).
[Backends](/docs/backends/) has the details for each.

## Paint a wallpaper [#wallpaper-props]

| prop | type | description |
|---|---|---|
| `id` | string | surface id; **required** — without it the whole root fails to parse |
| `output` | string | the screen to paint; omit for the primary screen. See [Pick a screen with `output`](#pick-a-screen-with-output) |

A wallpaper has no geometry props. It takes the size of its screen, and its subtree is
laid out against those dimensions. It sits behind every window as the desktop
background, and it reserves nothing.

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

Wallpapers work on X11, Wayland and macOS. Each backend makes one differently:

- **X11:** the wallpaper is pixels painted into the root background. It takes no clicks.
- **Wayland:** the wallpaper is a surface on the compositor's background layer. It takes
  no clicks. The compositor must implement `wlr-layer-shell` (Sway, Hyprland and river
  do). A fractional pixel scale is exact when the compositor has `wp_viewporter` (Sway,
  Hyprland and river do). Otherwise it is rounded to a whole number, and the wallpaper
  comes out too small or too large for its screen instead of covering it exactly.
- **macOS:** the wallpaper is a window pinned below all others, so a click on it does
  reach its handlers.

See [Backends](/docs/backends/).

## Pick a screen with `output`

`<panel>` and `<wallpaper>` both take `output`. Omit it for the primary screen.
**A name that no screen has removes the surface without an error.** What name to give
depends on the backend:

| backend | the name to give | the primary screen |
|---|---|---|
| X11 | the RandR output name, e.g. `"DP-2"` | the RandR primary; [Backends](/docs/backends/#run-on-x11) says what Tauler picks when there is none |
| Wayland | the compositor's screen name | the leftmost one |
| macOS | `ctx.output` only; Tauler sees only the primary screen | the only one Tauler sees |

## Find the file's own directory

Every file your layout loads can read where it lives: the layout file and everything it
imports. Three values hold it:

- `import.meta.dirname` is its directory;
- `import.meta.filename` is its absolute path;
- `import.meta.url` is the same path as a `file://` URL.

They are plain strings and open nothing. In a browser preview there is no file on disk:
`dirname` and `filename` are `undefined`, and `url` is the address the browser loaded the
file from. [Packages](/docs/packages/#shipping-a-program-with-a-package) use them to run
a program they ship.

## Expect a cold start on save

The file is watched and hot-reloaded. A reload is a cold start, not a refresh: every
subprocess restarts and all stream values are cleared. [Running
Tauler](/docs/running/#what-reloads-on-its-own) says what Tauler watches and what a
failed reload does.

A [store](/docs/data/shared-stores/) keeps its value, as long as the new layout still
declares it under the same name in the same file. **A store you rename, move to another
file, or drop loses its value.** A [local store](/docs/data/local-stores/#keep-a-store-from-starting-over)
whose component is only written once a stream has a value also starts over: the first run after a reload has no stream values.

## Show the wallpaper through a panel [#seeing-through-a-panel]

Tauler draws each panel on its own, so there is nothing behind it to show through. A
translucent background paints onto nothing. To give it something, Tauler binds the slice
of wallpaper that panel covers as an image named `tauler:root-bg`, for the duration of
one render. The `tauler:` scheme marks it as a resource Tauler binds rather than a file
to read, so no file on disk can shadow it (see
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
placed after the image paints above it, and the image stays the only absolutely
positioned sibling. Older versions of Tauler blanked the whole subtree when two or more
siblings were absolutely positioned.

The pixels come from Tauler's own `<wallpaper>` node, matched by screen. A wallpaper set
by another program — `feh`, `xwallpaper` — is not visible here. A panel on a screen with
no `<wallpaper>` gets no wallpaper behind it at all, rather than borrowing its
neighbour's.
