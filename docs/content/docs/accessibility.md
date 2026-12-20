---
title: Make your panels work with a screen reader
description: What a screen reader sees in a panel, which props name and activate elements, and what is not supported.
---

You want a person who uses a screen reader, such as Orca, to hear what your panel shows
and to press its buttons. Tauler builds what assistive technology sees from your layout
file. Each element becomes a node with a role and a name. An element with
`role="button"` and `on_click` can be activated from the screen reader. What you write in
the layout is what the screen reader gets.

Here `audio` is what [`useDispatch`](/docs/data/dispatch/) returned for a program that
mutes the sound:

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

The screen reader lists it as a push button named "Mute". Activating it fires the
element's `on_click`.

## Know the scope

- **Linux only.** On Linux, Tauler shows each panel to assistive technology through the
  platform accessibility API. On macOS it exposes nothing.
- **Panels only.** Wallpapers have no window and Dom surfaces are markup the browser
  handles, so neither appears in the tree.
- **Nothing is built until accessibility is on.** While accessibility is off for the
  session, Tauler builds no tree. A screen reader turns it on when it starts (see
  [Test it](#test-it)).

## Read what the screen reader gets

**Every element in the layout becomes a node.** A panel is drawn as pixels, so the tree
the screen reader sees is built from your layout file, not from the pixels. Nodes are
nested the way the elements are nested. Each node has its on-screen box as its bounds.

These tags get no node: `head`, `meta`, `link`, `style`, `script`, and `br`. Inline
`<svg>` is not supported in a layout at all (see [Elements](/docs/elements/)). For a chart
use `<D3Figure>`. Put a fixed SVG in an `<img>` with a `data:` URI.

**Give each panel one outermost element.** That element is the panel's window in the
tree. It is named the way any node is named (see below). A fragment of several elements
has no window. The screen reader then gets none of its elements, at most one empty,
unnamed node.

A node gets a role and a name. The panel's outermost element is always a Window,
whatever its `role`. The other elements get their role from this table:

| Element | Role |
| --- | --- |
| the panel's outermost element, whatever its `role` | Window |
| `role="button"` | Button |
| any other `role` value | Generic container |
| no `role`, `<img>` | Image |
| no `role`, any other element with a name | Paragraph |
| no `role`, any other element without a name | Generic container |

The name is the first of these that exists:

1. the `aria-label` prop,
2. the `title` prop,
3. all the text inside the element, joined together.

**Text takes no node of its own.** It becomes part of the name of the elements around it.
So a `<div>` holding `{used}%` is a paragraph named by what that text renders as.

**An `<img>` has no text, so give it `aria-label` or `title`.** `alt` is not read.

**Describe a `<D3Figure>` in an element around it.** A `<D3Figure>` appears in the tree as
an Image with no name. What it draws is not available to assistive technology.
`<D3Figure>` does not pass `aria-label` or `title` on to the node. So name it with an
element around it, such as `<div aria-label="CPU load, last 60 seconds">`, or with text
next to it.

**Only `role="button"` is understood.** Other `role` values do not fail. But they make the
node a generic container, even on an element that has a name or is an `<img>`.

## Make a button

A node can be activated when it has `role="button"` **and** `on_click`, and it is not the
panel's outermost element. That element is always the window and cannot be activated. So
put buttons inside a plain wrapper, as the example at the top does. Give the button an
`aria-label` when its text is not what a person should hear.

**Put `role="button"` and `on_click` on a block-level element.** Use a `<div>`, or a
`<span>` that is a flex or grid item. A `<span>` inside a run of text has no bounds in the
tree, so a screen reader cannot show where it is. A pointer cannot click it either (see
the rules on [Do something on a click](/docs/interaction/clicks/#rules)).

**A `<div on_click>` with no `role` cannot be activated.** It appears as a paragraph or
generic container, and a screen reader cannot click it. Pointer clicks are unaffected.

An element with `role="button"` and no `on_click` is a button node that does nothing when
activated.

## Know what activating a button does

Activation runs the element's own [`on_click`](/docs/interaction/clicks/), as a click
would: the same array of events, or the same handler function, runs. It goes straight to
that element, so no element on top of it takes the press. It fires even on an inline
`<span>` that a pointer cannot click.

A handler that reads the pointer receives a press at the top-left corner of the element.
The fields are described on [Do something on a click](/docs/interaction/clicks/#reference).
On activation they hold:

| Field | Value |
| --- | --- |
| `x`, `y` | `0` |
| `press_x`, `press_y` | `0` |
| `width`, `height` | the element's real width and height; `0` on an inline `<span>`, which has no box of its own |
| `buttons` | `1` |

**`on_drag` is not reachable from a screen reader.** Only the click action is supported.
Any other action is ignored.

## Test it

1. Turn accessibility on for the session. A screen reader such as Orca does this when it
   starts. Without one, run:

   ```sh
   busctl --user set-property org.a11y.Bus /org/a11y/bus org.a11y.Status IsEnabled b true
   ```

2. List the tree of a running Tauler with any AT-SPI client on the accessibility bus,
   such as Accerciser. Generic containers are left out of that list. Their children
   appear under the nearest node that is listed.

3. Check that every other element you expect has the role and name from the tables
   above. Check that activating a button node fires its `on_click`.

## Know the limits

- Only buttons can be activated. There are no links, checkboxes, sliders or text fields.
- `aria-label` and `title` take plain strings. Other `aria-*` props are ignored.
