---
title: Colour your layout with a theme
description: Choosing a built-in theme, writing your own, and the colour names a layout file can use.
---

You want your panel's colours to match the rest of your desktop, and to change them in one
place. Name what a colour is **for** (`bg-card`, `text-muted-foreground`, `border-border`),
and the **theme** you pick decides the actual colour. A theme is one set of colours for one
appearance, dark or light.

```jsx
---
theme:
  name: tokyonight-night
---
```

## Choose a built-in theme

Set `theme.name` in the layout file's frontmatter, as above. With no `theme:` block at all,
Tauler draws with `default-dark`.

| Theme                                                                    | Mode        | Notes                                              |
| ------------------------------------------------------------------------ | ----------- | -------------------------------------------------- |
| `default-dark`, `default-light`                                          | dark, light | Neutral greys. What you get when you name nothing. |
| `tokyonight-night`, `tokyonight-storm`, `tokyonight-moon`                | dark        | The three Tokyo Night dark styles.                 |
| `tokyonight-day`                                                         | light       | Tokyo Night's light style.                         |
| `catppuccin-mocha`, `catppuccin-macchiato`, `catppuccin-frappe`          | dark        | Catppuccin's three dark flavours.                  |
| `catppuccin-latte`                                                       | light       | Catppuccin's light flavour.                        |
| `rose-pine`, `rose-pine-moon`                                            | dark        | Rosé Pine's two dark styles.                       |
| `rose-pine-dawn`                                                         | light       | Rosé Pine's light style.                           |
| `kanagawa-wave`, `kanagawa-dragon`                                       | dark        | Kanagawa's two dark styles.                        |
| `kanagawa-lotus`                                                         | light       | Kanagawa's light style.                            |
| `everforest-dark`                                                        | dark        | Everforest, default contrast.                      |
| `gruvbox-material-dark`                                                  | dark        | Gruvbox Material, default contrast.                |

An unknown name stops Tauler at startup and lists the names it knows. A theme that can't be
loaded on a reload does not stop Tauler: see
[Running Tauler](/docs/running/#a-bad-edit-keeps-what-you-have) for what it keeps.

Every built-in theme except `default-dark` and `default-light` is made from a Neovim colour
scheme. Each scheme's licence ships with the theme in the repository:
[tokyonight.nvim](https://github.com/folke/tokyonight.nvim) (Apache-2.0),
[catppuccin/nvim](https://github.com/catppuccin/nvim),
[rose-pine/neovim](https://github.com/rose-pine/neovim),
[kanagawa.nvim](https://github.com/rebelot/kanagawa.nvim),
[everforest](https://github.com/sainnhe/everforest) and
[gruvbox-material](https://github.com/sainnhe/gruvbox-material) (all MIT).

### Set the mode

Every theme says whether it is dark or light. A theme named `tokyonight-night` is dark, and
`tokyonight-day` is light. No theme holds both.

`theme.mode` is optional:

- With **no theme named**, `mode: light` picks `default-light` instead of `default-dark`.
- With a theme named or given as a file, it **overrides** the mode that theme says. Only the
  label changes; the colours stay the theme's. The mode decides which `dark:` / `light:` class
  variants in your layout apply (see
  [Switch classes with `dark:` and `light:`](#switch-classes-with-dark-and-light)).

### Use your own theme file

Point `theme.file` at a YAML file instead of naming a built-in:

```jsx
---
theme:
  file: ~/.config/tauler/my-theme.yaml
---
```

**Name a built-in or a file, never both.** Naming both stops Tauler; it does not choose one.

## Write a theme file

```yaml
name: my-theme
mode: dark # or light
colors:
  background: "#1a1b26"
  foreground: "#c0caf5"
  card: "#14141e"
  card-foreground: "#c0caf5"
  # … every colour listed below
radius:
  lg: "0.625rem"
fonts:
  heading: "Lora"
```

`name` and `mode` are required. Colours are CSS colours, such as `#rrggbb`, `#rrggbbaa` or
`oklch(…)`. `radius` and `fonts` are optional.

**A theme file with a missing or invalid colour does not load.** This holds when it leaves a
required colour out, or gives any colour a value that is not a colour. Tauler stops at startup
and says which, instead of drawing elements with no colour.

### Define every required colour

| Colour                                                       | What it is for                                    |
| ------------------------------------------------------------ | ------------------------------------------------- |
| `background`, `foreground`                                   | The base surface and its text |
| `card`, `card-foreground`                                    | Raised panels and the text on them                |
| `popover`, `popover-foreground`                              | Floating plates (menus, launchers, notifications) |
| `primary`, `primary-foreground`                              | The accent and the text on it                     |
| `secondary`, `secondary-foreground`                          | A quieter filled surface and its text             |
| `muted`, `muted-foreground`                                  | Tracks and fills; de-emphasised text              |
| `accent`, `accent-foreground`                                | Selected or hovered rows and their text           |
| `destructive`, `destructive-foreground`                      | Errors and the text on them                       |
| `border`, `input`, `ring`                                    | Outlines, input outlines, the focus ring          |
| `ansi-black` … `ansi-white`, `ansi-bright-black` … `ansi-bright-white` | The 16 terminal colours             |

Apart from the `ansi-*` colours and `destructive-foreground`, these names follow
[shadcn/ui](https://ui.shadcn.com/docs/theming).

### Add optional colours

A theme may also define `chart-1` to `chart-5` (series colours). It may define the `sidebar`,
`sidebar-foreground`, `sidebar-primary`, `sidebar-primary-foreground`, `sidebar-accent`,
`sidebar-accent-foreground`, `sidebar-border` and `sidebar-ring` set (a sidebar's own surface
and accents). A layout using one a theme doesn't define gets no colour from it.

### Check the contrast

Aim for a contrast of at least **3:1** between each text colour and the surface it is drawn on:
`foreground` on `background`, `card-foreground` on `card`, `primary-foreground` on `primary`,
and so on. A theme file with a pair below that still loads. Tauler logs a warning naming the
pair. Every built-in theme clears it.

## Use theme colours in a layout

A colour name works in `bg-`, `text-` and `border-` classes, with an optional `/NN` opacity:

```jsx
<div class="bg-card text-card-foreground border border-border rounded-lg">
  <span class="text-muted-foreground">Memory</span>
  <div class="bg-ansi-red w-4 h-4" />
</div>
```

`rounded-<name>` reads `radius`, and `font-<name>` reads `fonts` (see
[Font roles](/docs/elements/#font-roles)). A name the theme doesn't define passes through as
an ordinary class.

**Unstyled text draws black.** Set the `background` and `foreground` colours yourself, with
`bg-background` and `text-foreground`.

### Switch classes with `dark:` and `light:`

A class prefixed `dark:` applies when the active theme's mode is dark. A class prefixed
`light:` applies when it is light. The other is dropped.

```jsx
<span class="text-sm light:font-semibold">12:45</span>
```

### Read a colour as a value [#colours-as-values]

A class can only paint with a colour. To hand a colour to something else, such as a terminal's
colour file or a gradient stop, read it from `ctx.theme`. It holds `name`, `mode` (`"dark"` or
`"light"`) and `colors`, keyed by the names above.

```jsx
const accent = ctx.theme.colors["primary"];      // "#7aa2f7"
const red = ctx.theme.colors["ansi-red"];
```

For a colour at an alpha, use `themeColor(name, alpha)` instead of adding hex digits by hand.
It returns a CSS colour string. `alpha` goes from `0` to `1`, and values outside are clamped.
`themeColor("primary", 0.13)` is the colour `bg-primary/13` paints, whatever form the theme
writes `primary` in. With no `alpha`, it returns the colour as the theme writes it.

```jsx
<div
  style={{
    backgroundImage: `linear-gradient(to right, ${themeColor("primary", 0.4)}, ${themeColor("primary", 0)})`,
    borderTop: `1px solid ${themeColor("border")}`,
  }}
/>
```

A name the theme doesn't define comes back as written, like a class. `themeColor("red", 0.5)`
is CSS `red` at half alpha. A name that isn't a CSS colour either is returned unchanged.

`ctx.theme` is the theme in use, so editing `theme` rewrites every value built from it. A
[Unit](/docs/units/) that writes another program's config from `ctx.theme` makes that program
follow the theme with no sync script.
