---
title: Do something on a click
description: Put a handler on an element so that a click sends an event or changes a value.
template: article
---

You want a part of your panel to react when you click it. Put `on_click` on an element,
and a click on it sends events to other programs, changes a value the layout keeps, or
both. The value of `on_click` is a **handler**.

```jsx
import { store } from "tauler";

const desk = store({ clicks: 0 });

export default () => (
  <root>
    <panel id="bar" anchor="top" width={ctx.screen_width} height={32}>
      <div on_click={() => { desk.clicks += 1; }}>clicked {desk.clicks} times</div>
    </panel>
  </root>
);
```

## How it works

A handler has two forms. An array is a list of events, built ahead of time with
[`useDispatch`](/docs/data/dispatch/), and a click sends them as they stand. A function
is called when the click happens: it can write a [store](/docs/data/shared-stores/), and
it can return a list of events to send. On a click, Tauler runs the handler of the
topmost element painted over that point that carries one. Nothing beneath it runs. The
click itself changes nothing on screen: the layout runs again when a store changes, or
when a program prints a line that differs from its last one.

## Common tasks

### Send an event

Give an array of events. The core example has no program to send to, so this one uses
`tauler-i3`:

```jsx
const [i3, dispatch] = useService("~/.cargo/bin/tauler-i3");

<div on_click={[dispatch.switchWorkspace({ workspace: "1: web" })]}>web</div>
```

### Send events to several programs

One gesture can address several programs, one event each:

```jsx
const [, i3] = useService("~/.cargo/bin/tauler-i3");
const [notes, notify] = useService("~/.cargo/bin/tauler-notify");

<div on_click={[
  i3.switchWorkspace({ workspace: "1: web" }),
  ...(notes?.notifications ?? []).map((n) => notify.dismiss({ id: n.id })),
]}>web, and clear notifications</div>
```

### Change a value the layout keeps

Give a function that writes a store. It returns nothing. This one resets the count:

```jsx
<div on_click={() => { desk.clicks = 0; }}>reset</div>
```

### Decide what to send when the click happens

Give a function that returns the list. It receives the pointer. This one sets the volume
through the program in [Offload state to an external program](/docs/data/services/):

```jsx
const [, dispatch] = useService("~/.config/tauler/bin/volume");

<div class="h-2 w-full" on_click={(p) => [dispatch.set({ value: Math.round(p.x / p.width * 100) })]} />
```

### React to the right button only

Give a function that tests `p.buttons`, where `2` is the secondary button:

```jsx
<div on_click={(p) => { if (p.buttons & 2) desk.clicks += 1; }}>clicked {desk.clicks} times</div>
```

### Make a click reach a screen reader

Add `role="button"`, and an `aria-label` when the text is not what a person should hear.
[Accessibility](/docs/accessibility/#know-the-scope) says where a screen reader can reach
it:

```jsx
<div role="button" aria-label="Mute" on_click={[audio.mute()]}>🔇</div>
```

## Rules

**Put handlers on block-level elements.** A click reaches `on_click` only on an element that has a
box of its own: a block-level element such as a `<div>`, an `inline-block` element, or any element that is a flex or grid item. A plain inline
element like a `<span>` in a run of text has no box, so a click on it never reaches its handler. A screen
reader can still activate it if it has `role="button"`; see [Accessibility](/docs/accessibility/).

```jsx
// Nothing happens: the span is inline, so it has no box to click.
<p>PRs: <span on_click={[gh.open({ repo })]}>{count}</span></p>

// Works: the div is block-level, so it has one.
<div class="flex flex-row">
  <div on_click={[gh.open({ repo })]}>{count}</div>
</div>
```

You do not have to guess which case you are in. The first click on the surface logs a
warning that names the element by its tag, and by its id and class if it has them:

```
WARN on_click on a node that is never painted on its own — inline elements
     cannot take clicks; move the handler to a block-level element
     node=<span id="pr-count" class="text-[11px]">
```

**Do not cover a clickable element with another handler.** Only the topmost painted
element that carries a handler takes the click. Nothing passes the click on to the
elements below. `on_drag` counts as a handler, so an element that only drags still covers
a clickable one beneath it.

**Reach for the array unless you need the pointer or a store.** The array is data and
cannot fail when the click happens.

**Return the events a function builds.** An event that is built and not returned is not
sent. A function that builds one and returns nothing logs a warning, once for each event name
and program until the layout reloads. Return `[]` to send nothing on purpose:

```jsx
// Sends nothing, and logs a warning: the braces need a `return`.
<div on_click={() => { audio.mute(); }}>mute</div>

// Works.
<div on_click={() => { desk.clicks += 1; return [audio.mute()]; }}>mute</div>
```

**Check `p.buttons` to act on one button.** Every mouse button runs `on_click`. See
[React to the right button only](#react-to-the-right-button-only).

**Put handlers in a `<panel>`.** On Linux a wallpaper takes no clicks. On macOS a
wallpaper is a window of its own, so a click on it does reach its handlers.

## Reference

### `on_click={handler}`

| form | type | what a click does |
|---|---|---|
| array | a list of events, each from `dispatch.name(data?)` | sends each event to its program |
| function | `(p) => events \| undefined` | calls the function, then sends the list it returns, if any |

The function receives the pointer, **relative to the element**, in CSS pixels:

| field | meaning |
|---|---|
| `p.x`, `p.y` | offset from the element's top-left; for a rotated or scaled element, from the top-left of its bounding box |
| `p.press_x`, `p.press_y` | where the button went down; on a click, equal to `p.x`, `p.y` |
| `p.width`, `p.height` | the element's size; for a rotated or scaled element, the size of its bounding box |
| `p.buttons` | bitmask of held buttons: `1` primary, `2` secondary, `4` middle |

### Behaviour

- **Before the first value.** A handler works from the first run.
- **On a click.** An element with both `on_click` and `on_drag` runs both. Each event
  goes only to its own program, as one line of JSON with nothing wrapped around it, so a
  program never learns that a click caused it. Events for different programs are
  delivered separately and in no promised order. An event for a program the layout has
  not named is skipped; see [Send events to an external program](/docs/data/dispatch/#rules).
- **On the scroll wheel.** Scroll wheel motion is not a click. X11 reports it as button
  presses 4 to 7, and those are dropped.
- **When it updates.** A click causes a run of the layout only through what it changes: a
  store change causes one, and an event causes one when its program prints a line that
  differs from its last one.
- **On errors.** A handler that throws is logged on every click. It sends no event, and every store
  is left as it was. On the desktop, a handler still running after 250 ms is stopped, and
  the same happens. An endless loop therefore does not freeze your panels.
- **On a reload.** Handlers are built again on every run, so a saved layout file's
  handlers apply from its first run.

## Related

- [Send events to an external program](/docs/data/dispatch/): building the events a
  handler sends, and when they are delivered.
- [Share state across the layout](/docs/data/shared-stores/): what a write from a
  handler does.
- [Build a control that drags](/docs/interaction/drags/): `on_drag`, for a handler that
  follows the pointer.
- [Accessibility](/docs/accessibility/): which clicks a screen reader can make.
- [Elements and styling](/docs/elements/#clicks): which elements have a box.
