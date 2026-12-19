---
title: Accessibility
description: What a screen reader sees in a Panel, which props name and activate elements, and what is not supported.
---

On Linux, Tauler shows each Panel to assistive technology — a screen reader such as Orca —
through the platform accessibility API, and lets the reader click buttons. A Panel is drawn
as pixels, so the tree the reader sees is built from your layout file, not from the pixels.
What you write in the layout is what it gets.

## Know the scope

- **Linux only.** On macOS Tauler exposes nothing to assistive technology.
- **Panels only.** Wallpapers have no window and Dom surfaces are markup the browser
  handles, so neither appears in the tree.
- **Nothing is built until accessibility is on.** While accessibility is off for the
  session, Tauler builds no tree. A screen reader turns it on when it starts (see
  [Test it](#test-it)).

## Read what the reader gets

Give the Panel one outermost element. That element is the Panel's window in the tree, named the way any node is named (see below). If the Panel holds a fragment of several elements, it has no window: the reader gets none of its elements, at most one empty, unnamed node. Every element in the
layout becomes a node, nested the way the elements are nested, with its on-screen box as
its bounds. These tags get no node: `head`, `meta`,
`link`, `style`, `script`, and `br`. Inline `<svg>` is not supported in a layout at all (see
[Elements](/docs/elements/)); for a chart use `<D3Figure>`, and put a fixed SVG in an `<img>` with a `data:` URI.

A node gets a role and a name:

| Element | Role |
| --- | --- |
| `role="button"` | Button |
| any other `role` value | Generic container |
| no `role`, `<img>` | Image |
| no `role`, any other element with a name | Paragraph |
| no `role`, any other element without a name | Generic container |
| the Panel's outermost element, whatever its `role` | Window |

The name is the first of these that exists:

1. the `aria-label` prop,
2. the `title` prop,
3. all the text inside the element, joined together.

Text takes no node of its own. It becomes part of the name of the elements around it, so a
`<div>` holding `{used}%` is a paragraph named by what that text renders as. An `<img>` has
no text, so give it `aria-label` or `title`; `alt` is not read.

A `<D3Figure>` appears in the tree as an Image with no name, and what it draws is not
available to assistive technology. `<D3Figure>` does not pass `aria-label` or `title` on to
the node, so describe the figure in an element around it, such as
`<div aria-label="CPU load, last 60 seconds">`, or in text next to it.

Only `role="button"` is understood. Other `role` values do not fail, but they make the node
a generic container, even on an element that has a name or is an `<img>`.

## Make a button

A node is activatable when it has `role="button"` **and** `on_click`, and it is not the
Panel's outermost element. That element is always the window and cannot be activated, so
put buttons inside a plain wrapper. Give the button a label when its text is not what a
person should hear. Here `audio` is what
[`useDispatch`](/docs/data/dispatch/) returned for a program that mutes the sound:

```jsx
<div class="flex">
  <div
    role="button"
    aria-label="Mute"
    on_click={[audio.mute()]}
    class="px-3 py-1 rounded bg-secondary text-secondary-foreground"
  >
    🔇
  </div>
</div>
```

The reader lists it as a push button named "Mute". Activating it fires the element's
`on_click`.

A `<div on_click>` with no `role` is **not** activatable: it appears as a paragraph or
generic container and a reader cannot click it. Pointer clicks are unaffected. An element
with `role="button"` and no `on_click` is a button node that does nothing when activated.

## Know what Activate does

Activation runs the element's own [`on_click`](/docs/interaction/clicks/), as a click
would: the same array of events, or the same handler function, runs. It goes straight to
that element, so no element on top of it takes the press, and it fires even on an inline
`<span>` that a pointer cannot click. A handler that
reads the pointer receives a press at the top-left corner of the element, with `x`, `y`,
`press_x` and `press_y` of `0`, the element's real `width` and `height`, and `buttons` of
`1`. On an inline `<span>`, which has no box of its own, `width` and `height` are `0`.

`on_drag` is not reachable by a reader. Only the click action is supported; any other
action is ignored.

Put `role="button"` and `on_click` on a block-level element — a `<div>`, or a `<span>` that
is a flex or grid item. A pointer click cannot reach a handler on a `<span>` inside a run of text (see
[Clicks](/docs/elements/#clicks)), and such an element has no bounds in the tree, so a
reader cannot show where it is.

## Test it

Turn accessibility on for the session first. A screen reader such as Orca does this when it starts; without one, run `busctl --user set-property org.a11y.Bus /org/a11y/bus org.a11y.Status IsEnabled b true`. Then any AT-SPI client on the accessibility bus can list the tree of a running Tauler. Generic
containers are left out of that list, and their children appear under the nearest node
that is listed. Check that every other element you expect has the role and name from the
tables above, and that
activating a button node fires its `on_click`.

## Know the limits

- Only buttons can be activated. There are no links, checkboxes, sliders or text fields.
- `aria-label` and `title` take plain strings. Other `aria-*` props are ignored.
