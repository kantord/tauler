---
title: Read the connected screens
description: Read the connected screens without running a program.
template: article
---

You want a panel on every screen, and the list of screens changes when you plug one in
or remove one. Tauler gives you that list itself, so there is no program to write. A
stream that Tauler answers itself is a **built-in stream**. There is one,
`tauler:outputs`, the connected screens.

```jsx
export default function render() {
  const outputs = useJSONStream("tauler:outputs") ?? [];
  return (
    <root>
      {outputs.map((o) => (
        <panel id={`bar-${o.name}`} output={o.name} anchor="top"
               width={o.screen_width} height={32}>
          <div class="flex h-full items-center px-2">{o.name}</div>
        </panel>
      ))}
    </root>
  );
}
```

## How it works

Tauler reads the screens from the X server through RandR. It gives a new value whenever
a screen is connected, removed or resized. You read the value with `useJSONStream`, like
any other stream. It follows the same rules: one value, the latest, and a new run of the
layout when it changes. `tauler:outputs` is never a file to read or a program to run, so
no file on disk can take its place.

## Common tasks

### Leave out one screen

Filter the array before you map over it. The example draws no panel on `HDMI-1`:

```jsx
{outputs.filter((o) => o.name !== "HDMI-1").map((o) => (
  <panel id={`bar-${o.name}`} output={o.name} anchor="top"
         width={o.screen_width} height={32}>…</panel>
))}
```

### Read only the primary screen

Use `ctx`, which needs no stream:

```jsx
<panel id="bar" anchor="top" width={ctx.screen_width} height={32}>…</panel>
```

### Show a picture of the wallpaper behind a panel

Set an `<img>`'s `src` to `tauler:root-bg`. It shows only when your layout draws a
`<wallpaper>` on the same screen. It is an image, not a stream. See
[Seeing through a panel](/docs/layout-file/#seeing-through-a-panel).

```jsx
<img src="tauler:root-bg" style={{ position: "absolute", top: 0, left: 0,
                                   width: "100%", height: "100%" }} />
```

## Rules

**Fall back to an empty array.** The value is `null` until the first one arrives.

**Run on X11, or on Wayland with Xwayland.** `tauler:outputs` asks the X server through
RandR. On a display server with no X server, it never has a value.

| Backend | Value |
|---|---|
| X11 | Every connected screen that is switched on |
| Wayland | A value only when Xwayland is running. The names are the ones Xwayland reports. They need not be the names the compositor uses for `output`. |
| macOS | None. There is no X server, so the example above draws nothing. |

**Spell the name exactly.** Any other stream name is run as a program, even one that
starts with `tauler:`.

**Pass no script.** A built-in stream takes one argument, its name. With a script as
well, the stream never gets a value and stays `null`.

**Give each panel its own `id`, and a `width` and a `height`.** A panel that lacks one
of them is an error for the whole layout. `anchor` supplies no size.

## Reference

### `useJSONStream("tauler:outputs")`

Returns an array with one object for each connected screen that is switched on, in no
fixed order. A screen that is connected but switched off is left out:

| field | description |
|---|---|
| `name` | the name RandR gives the screen, such as `DP-2` |
| `x`, `y` | the screen's position, in physical pixels |
| `width`, `height` | the screen's size, in physical pixels |
| `screen_width`, `screen_height` | the screen's size, in logical pixels |
| `dpr` | device pixels per logical pixel |

### Names that start with `tauler:`

A layout writes two names with this prefix:

| Name | Kind | What it gives you |
|---|---|---|
| `tauler:outputs` | stream | The connected screens, as a JSON array |
| `tauler:root-bg` | image | The slice of your `<wallpaper>` behind a panel. A wallpaper another program sets does not show. See [Seeing through a panel](/docs/layout-file/#seeing-through-a-panel) |

### Behaviour

- **Before the first value.** `null`.
- **When it updates.** When a screen is connected, removed, moved or resized.
- **On errors.** With no X server to ask, the stream has no value and stays `null`.
  Tauler logs the reason.
- **On a reload.** Saving the layout file clears the value. A new one arrives at once.

## Related

- [Read a value from an external program](/docs/data/streams/): the rules every stream
  follows.
- [The layout file](/docs/layout-file/#ctx): `ctx.screen_width` and `ctx.screen_height`
  for the primary screen.
- [Backends](/docs/backends/): how `output` names a screen on each display server.
