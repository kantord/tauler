---
title: Build a layout from HTML elements and style it
description: The HTML elements a layout file can contain, how text works, and how class and style apply to them.
---

You want text, boxes and images on your panel, styled the way you like. You write the
same tags you would write for a web page. A layout file's content is **HTML elements**.
The tag you write behaves the way that tag behaves: a `<div>` stacks its children, a `<p>`
has margins, an `<h1>` is large and bold.

```jsx
<div class="flex flex-col gap-2 px-3 py-2">
  <h2 class="text-[10px] text-muted-foreground">DISK</h2>
  <p class="text-[13px] text-foreground">
    root <span class="font-bold">{used}%</span> of {total}
  </p>
</div>
```

## Write text as a bare value [#text-has-no-element]

There is no tag that means "text". **Writing a bare value in the tree is what makes text**,
and it is the only thing that does:

```jsx
<span class="text-[12px]">{time}</span>
<span class="text-[12px]">battery {level}%</span>
```

Text takes its styling from the element around it, exactly as in HTML. To style part of a
sentence, wrap that part:

```jsx
<p class="text-[11px] text-muted-foreground">
  {count} open <span class="text-foreground font-bold">PRs</span>
</p>
```

Numbers, like strings, become text. `false`, `null` and `undefined` render nothing, so the
usual `{cond && <div/>}` idiom works.

## Pick a tag by its preset [#which-tags-exist]

Every HTML tag except `<svg>` is accepted. What differs between them is the **preset**: the
styling a tag carries from its name alone.

| tags | what the preset gives them |
|---|---|
| `div`, `section`, `nav`, `article`, `header`, `footer`, `main` | `display: block` |
| `p`, `blockquote`, `figure` | block, plus vertical margins; `blockquote` and `figure` also get 40px side margins |
| `h1`–`h6` | block, bold, sized by level |
| `ul`, `ol`, `li`, `dl`, `dd` | block; `ul`, `ol` and `dd` are indented 40px |
| `hr` | block, auto side margins (see the next table) |
| `b`, `strong` | bold |
| `i`, `em`, `cite` | italic |
| `code`, `kbd`, `samp`, `pre` | monospace |
| `small`, `big`, `sub`, `sup` | relative sizing |
| `s`, `del` / `u`, `ins` | strike-through / underline |
| `span`, and any tag with no preset | `display: inline` |
| `img` | image; `src` is **required** |
| `br` | a line break |

The presets are Chromium's, so most of what you know about default HTML rendering holds.
A tag nothing has ever heard of is inline, which is also what a browser does.

`<style>`, `<script>`, `<head>`, `<meta>` and `<link>` are dropped along with their
contents.

### Expect these tags to differ from a browser [#where-tags-differ]

| tags | what you get in Tauler |
|---|---|
| `hr` | a 1px border width but no border style, so no line shows until you add one (`border-solid`) |
| `fieldset` | a border width but no border style, so no border shows |
| `li` | a plain block, so no bullet or number |
| `table`, `tr`, `td` | no preset, so they are inline and their cells run together on one line. Use flex or grid for columns, or set `display: table`, `table-row` and `table-cell` yourself in `style` (there are no `table` classes). |
| `a`, `button` and other links and form controls | no preset, so plain inline, with no underline or button box |

### Know what fails [#not-supported]

- **Inline `<svg>`** is an error. To draw from data, use a
  [`<D3Figure>`](/docs/components/#d3figure). A fixed SVG goes in a `data:` URI instead:
  `<img src="data:image/svg+xml,<svg …>" />`
- **Nesting deeper than 32 elements** is an error rather than a crash. No real layout
  comes close.

## Style with `class` and `style` [#styling-class-and-style]

**`class` carries Tailwind utilities**, and doubles as the place theme tokens are written:

```jsx
<div class="flex flex-row items-center gap-2 rounded-lg bg-card px-3 py-2">
```

An unknown class is inert rather than an error. Theme tokens, such as `bg-card`,
`text-muted-foreground` and `border-border`, are replaced with the values in the active
theme before rendering. `rounded-lg` and the other radius sizes are tokens only in a theme
that defines them. In any other theme they are plain Tailwind. See
[Themes](/docs/themes/) for the names and for how to choose or write a theme.

**`style` takes an object, not a CSS string.** That is what lets a value be computed per
tick:

```jsx
<div
  class="rounded-md px-2 py-1"
  style={{ backgroundColor: load > 0.9 ? "#f38ba8" : "transparent" }}
/>
```

Property names are camelCase (`backgroundColor`, `maxWidth`). A bare number on a length
(`width`, `padding`, `fontSize`) means logical pixels. Unitless properties such as
`opacity` and `flexGrow` keep the plain number.

`style` wins over `class`, and `class` wins over the tag's preset. This is the same order
CSS uses.

## Choose fonts [#fonts]

Set fonts in the layout file's frontmatter (or, on the legacy path, `config.yaml`):

```yaml
fonts:
  primary: "Inter Variable"
  emoji: "Noto Color Emoji"
  extra:
    - "Lora"
    - "JetBrains Mono"
    - path: "~/.fonts/MyIconFont.ttf"
```

`fonts.primary` and `fonts.emoji` fill fixed roles: the sans-serif default, and the
fallback used for emoji glyphs. Both are found through fontconfig.

`fonts.extra` registers further fonts with no assigned role. Each is usable by name from
wherever you want it in the layout file. An entry is either a family name or a `path:` to
one exact file. A family name is resolved through fontconfig the same way `primary` is. A
`path:` is for a font that isn't installed system-wide. A `path:` font goes by the family
name stored in the file, not by its file name.

Reach an extra font with a Tailwind-style arbitrary class, `font-[Name]`. Spaces in a
multi-word family become underscores:

```jsx
<span class="font-[Lora]">Heading</span>
<span class="font-[JetBrains_Mono]">12:45</span>
```

It works like any other arbitrary class, such as `text-[10px]`.

### Give a font a role [#font-roles]

A theme can also assign fonts to **roles**. This is the same idea as `bg-card` or
`rounded-lg` in [Style with `class` and `style`](#styling-class-and-style), just for fonts.
A theme's `fonts:` map names a role and points it at a font. A layout file reaches that
role with `font-<role>`:

```yaml
# in a theme file
fonts:
  heading: "Lora"
```

```jsx
<h2 class="font-heading">DISK</h2>
```

`font-heading` resolves to `font-[Lora]` at render time. It draws in Lora because you
registered `"Lora"` above, in `fonts.extra`.

A role the active theme doesn't define passes through unchanged. This includes
`font-sans`, `font-serif` and `font-mono`. A theme may define `sans`, `serif` or `mono` in
its `fonts:` map to override them. If it doesn't, they draw in these fonts:

| class | font when the theme does not define it |
|---|---|
| `font-sans` | `fonts.primary`, or the sans-serif font fontconfig picks |
| `font-mono` | the monospace font fontconfig picks |
| `font-serif` | another font: Tauler picks no serif font |

### Expect fewer font settings on macOS [#fonts-on-macos]

On a system without fontconfig, such as macOS, `fonts.primary` and `fonts.emoji` have no
effect. Every installed font is registered already.

## Measure text with `measureText` [#measure-text-measuretext]

`measureText(text, { family, size, weight, style })` measures how wide Tauler draws `text`,
in logical pixels. Use it to size a margin to its widest label, to drop labels that would
overlap, or to shorten a label that does not fit:

```jsx
const font = { family: "Inter, sans-serif", size: 11 };
const margin = Math.max(...labels.map((label) => measureText(label, font).width)) + 4;
```

| option | type | default | description |
|---|---|---|---|
| `family` | string | required | a CSS `font-family` list, such as `"JetBrains Mono, monospace"` |
| `size` | number | required | the font size in logical pixels, greater than 0 |
| `weight` | number | `400` | from 1 to 1000 |
| `style` | string | `"normal"` | `"normal"`, `"italic"` or `"oblique"` |

It returns `{ width, ascent, descent }`. `ascent` and `descent` are how far the family's
first font reaches above and below the baseline. All three are rounded to 1/64 of a pixel.

The text is measured as one line, exactly as written. Spaces are kept, and each tab or
line-break character counts as a space.

`family` is resolved the way a `fontFamily` style is, so the width is the width of what
appears. `family` is a CSS family list, so [font roles](#font-roles) do not apply to it.
To measure text set in `font-heading`, pass the family the role points at, `"Lora"` in the
example above, not `"heading"`.

The same call gives the same answer for as long as the fonts stay the same, everywhere in
the layout file. This includes a [D3Figure's](/docs/components/#d3figure) `draw`.

- **A family that is not installed** is measured in the font Tauler falls back to, so it
  does not fail.
- **Bad arguments throw a `TypeError`.** These are an empty `family`, a `family` that is
  not a CSS family list (such as `"a;b"`), a `size` that is not a positive number, and a
  `text` that is not a string.
- **On another machine** the widths can differ, because they depend on the fonts
  installed.
- **In a browser**, `measureText` measures with the browser's font for `family`. That may
  not be the font your desktop uses.

## Make an element clickable [#clicks]

Put `on_click` on an element with a box of its own, such as a `<div>`. A `<span>` in a run
of text has no box, so a handler there never fires. See
[Do something on a click](/docs/interaction/clicks/#rules).

## Convert a file from `container` / `text` / `tw` [#coming-from-container--text--tw]

Earlier versions had three node types and a `tw` attribute. The mapping is mechanical:

| before | now |
|---|---|
| `<container tw="…">` | `<div class="…">` |
| `<text tw="…">x</text>` | `<span class="…">x</span>` |
| `<image src="…" />` | `<img src="…" />` |
| `src="root-bg"` | `src="tauler:root-bg"` |

One thing a rename cannot fix. `<container>` defaulted to `display: inline`, while `<div>`
is `display: block`. Any element you relied on being inline without saying so will lay out
differently, so re-read a converted file rather than trusting the substitution.
