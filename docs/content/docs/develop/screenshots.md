---
title: Render a layout to an SVG
description: Render a layout to an SVG file with tauler-screenshot, for docs, tests and quick iteration.
---

You want a picture of a layout: for documentation, to compare a layout before and after a
change, or to try a layout without restarting Tauler. `tauler-screenshot` renders a layout
to an SVG file without starting Tauler. The picture is what Tauler draws, with three main
differences. Streams are empty, `ctx` has no screen, and imports do not resolve.
[Know what a screenshot cannot show](#know-what-a-screenshot-cannot-show) lists them all.

## Install it

```sh
cargo install tauler-screenshot
```

## Render a layout

```sh
tauler-screenshot --input card.jsx --output card.svg --theme light --width 300
```

`--input` is a JavaScript module whose default export returns the layout:

```jsx
export default () => (
  <div class="flex flex-col gap-2 rounded-lg bg-card p-4 text-card-foreground">
    <span class="font-bold">Battery</span>
    <span class="text-muted-foreground">82%</span>
  </div>
);
```

The tool prints `wrote card.svg (<n> bytes)` to stderr when it finishes.

### Render a layout.op.mdx

`--input` also accepts a `layout.op.mdx`:

```sh
tauler-screenshot --input ~/.config/tauler/layout.op.mdx --output bar.svg
```

The tool splits off the YAML frontmatter the way Tauler does. Then it evaluates the
JavaScript after it.

Only the `theme` part of the frontmatter affects the render. [Pick a
theme](#pick-a-theme) says how it combines with the theme flags.

The tool stops with a message that names the problem in three cases:

- the frontmatter block is not terminated;
- the frontmatter is not valid configuration YAML;
- a theme file is missing or incomplete.

## Pick a theme

```sh
tauler-screenshot --input card.jsx --output card.svg --theme-name catppuccin-mocha
```

The render uses the first theme it finds in this list:

1. `--theme-file`, a theme YAML file. It must define every core and ANSI token.
2. `--theme-name`, a [built-in theme](/docs/themes/) by name, such as `tokyonight-night`.
3. `theme.file` or `theme.name` in the frontmatter of a `layout.op.mdx`.
4. `--theme dark` or `--theme light`: the default dark or default light theme.
5. `default-dark`.

`--theme` also sets the mode of a theme given by `--theme-name` or `--theme-file`. It does
not change a frontmatter theme. A frontmatter theme renders in the mode the theme carries,
and `theme.mode` is ignored.

Some rules apply to the frontmatter theme only:

- A leading `~/` in `theme.file` is expanded.
- Setting both `theme.file` and `theme.name` is an error.
- With `--theme-file` or `--theme-name`, the tool does not read `theme.file` or
  `theme.name` at all. Setting both, or naming a missing file, is then not an error.

An unknown `--theme` value is rejected with `expected dark or light`. An unknown
`--theme-name` stops the tool and lists the built-in names.

### Render a swatch

Use `--swatch` to check a theme you are writing:

```sh
tauler-screenshot --swatch --theme-file my-theme.yaml --output swatch.svg
```

`--swatch` replaces `--input` with a generated scene. The scene shows every theme token,
the main text colours on the surfaces they are drawn on, the ANSI colours and a few
components.

## Know what the SVG looks like

The tool does not start Tauler. It uses the same evaluation, theming and layout steps as
Tauler.

- **Vector.** The SVG is sized to the content. Its height follows the layout, and the width
  is `--width`.
- **Text is paths.** Text is drawn as glyph outlines, not `<text>` elements, so a viewer
  does not need the font installed. Bitmap colour glyphs, such as emoji from a bitmap emoji
  font, are embedded as images.
- **Padded.** The layout has a 16 px margin on every side. `--width` includes both
  margins.

## Know what a screenshot cannot show

- **One file.** A layout that imports other files fails. Relative imports such as
  `./components/Clock.jsx` and package imports such as `@gh/owner/repo` do not resolve.
  Render a layout that fits in one file.
- **No screen.** `ctx` holds only `theme`. `ctx.screen_width`, `ctx.screen_height`,
  `ctx.output` and `ctx.dpi` are `undefined`.
- **Streams are empty.** Streams do not run. `useStringStream` returns `""` and
  `useJSONStream` returns `null`. A layout that reads [live data](/docs/data/streams/)
  renders its empty state. To show populated values, write them into the layout as
  constants.
- **Stores start fresh.** Every store shows its default value.
- **Image files are blank.** An `<img>` whose `src` is a file path draws nothing. A `data:`
  URL works.
- **D3 figures are blank.** A [`<D3Figure>`](/docs/components/#d3figure) draws nothing.

## Make the output reproducible

Without font flags, the tool takes fonts from the machine. It uses fontconfig, or the
system font folders where there is no fontconfig, as on macOS. Two machines with different
fonts produce different SVGs from the same input. The `fonts` part of the frontmatter is
ignored.

To get the same SVG on every machine, pin the fonts and turn the lookup off:

```sh
tauler-screenshot --input card.jsx --output card.svg \
  --font-path ./fonts/Inter.ttf \
  --symbol-font-path ./fonts/symbols.ttf \
  --files-only
```

**`--files-only` needs `--font-path`.** Without it, there is no font to draw text with, and
the output contains no text.

### Put screenshots in docs

Render each example layout in a script and commit the SVGs, or generate them in your docs
build. Pin the fonts as above, so a regenerated image does not change when the machine
does. Render once with `--theme light` and once with `--theme dark`.

## Options

| Flag                 | Default        | Meaning                                                                                 |
| -------------------- | -------------- | --------------------------------------------------------------------------------------- |
| `--input`            | none           | Path to the JSX source or `layout.op.mdx`. Required unless `--swatch` is given.         |
| `--output`           | none, required | Path to write the SVG to.                                                               |
| `--theme`            | none           | `dark` or `light`. See [Pick a theme](#pick-a-theme).                                   |
| `--theme-name`       | none           | A [built-in theme](/docs/themes/) by name. See [Pick a theme](#pick-a-theme).           |
| `--theme-file`       | none           | A theme YAML file. See [Pick a theme](#pick-a-theme).                                   |
| `--width`            | `400`          | Document width in CSS pixels, including the 16 px margins.                              |
| `--font-path`        | none           | A TTF or OTF file to use as the primary sans-serif font.                                |
| `--symbol-font-path` | none           | The symbol font file used for `<Icon>` glyphs. Without it, fontconfig picks one, unless `--files-only` is set. |
| `--files-only`       | off            | Register only `--font-path` and `--symbol-font-path`; ignore the fonts on the machine.  |
| `--swatch`           | off            | Render a swatch scene for the theme instead of `--input`.                               |
| `--classes-out`      | none           | Also write every Tailwind class in the rendered tree, one per line.                     |
| `--geometry-out`     | none           | Also write the box of every painted node with a non-zero size as JSON, in CSS pixels.   |

## Use it as a library

The `tauler-screenshot` crate exposes the same render as one function:

```rust
let shot = tauler_screenshot::render(
    r#"export default () => <span class="text-foreground">Hello, world</span>;"#,
    &tauler_screenshot::Options::default(),
)?;
std::fs::write("hello.svg", &shot.svg)?;
```

`render` accepts a whole `layout.op.mdx` as well as plain JSX. It returns an `Error` when
the frontmatter, a theme file or the source does not parse or evaluate.

`Options` holds the render settings:

- `theme`, a `ThemeMode`;
- `width`;
- `font_path`, `symbol_font_path` and `files_only`;
- `palette`, a theme: the counterpart of `--theme-name` and `--theme-file`.

`Options::default()` is the dark theme at width 400, with fonts from the machine. A
`palette` takes precedence over the frontmatter theme, as the flags do in [Pick a
theme](#pick-a-theme). The frontmatter's `theme.file` and `theme.name` are then not read
or checked.

The returned `Screenshot` holds:

- `svg`, the document as a string.
- `classes`, the set of Tailwind classes in the rendered tree.
- `geometry()`, the box of every painted node with a non-zero size, in CSS pixels. Each box
  has a `path` of dot-joined child indices (`"0.1"`), and `x`, `y`, `width` and `height`.

**Font settings are shared by the whole process.** A later `render` call with a different
`font_path` replaces the fonts of the earlier one.
