---
title: Build a control that drags
description: Turn the pointer's position into a value while the button is held.
template: article
---

You want a slider or a dial: hold the button, move the pointer, and a value follows. Put
`on_drag` on an element, and it receives the pointer on the press and as it moves, until
the button is released. An element that turns that into a value is a **control**.

```jsx
import { store } from "tauler";

const lamp = store({ level: 50 });

export default () => (
  <root>
    <panel id="lamp" anchor="top" width={200} height={32}>
      <div class="h-full w-full" on_drag={(p) => {
        lamp.level = Math.max(0, Math.min(100, Math.round(p.x / p.width * 100)));
      }}>{lamp.level}%</div>
    </panel>
  </root>
);
```

## How it works

Pressing an element with `on_drag` captures the pointer, the way a slider on a web page
works. Every movement until release goes to that element, even off the panel. The handler
receives two points, both relative to the element: where the pointer is, and where the
button went down. A control holds no value of its own. Its handler writes a
[store](/docs/data/shared-stores/) or dispatches to a [service](/docs/data/services/),
and the control draws whatever value comes back on the next run.

## Common tasks

### Use a shipped control

`<Slider>`, `<Knob>` and `<ScrollArea>` do the arithmetic. `on_change` receives the value
and returns events or writes a store. See
[Control components](/docs/components/#control-components):

```jsx
import { Slider } from "@ui/slider";

<Slider value={audio?.volume ?? 0} step={5}
        on_change={(v) => dispatch.set({ value: v })} />
```

### Send a position to a program

Return a list of events from the handler. This one sets the volume through the program in
[Offload state to an external program](/docs/data/services/):

```jsx
const [, dispatch] = useService("~/.config/tauler/bin/volume");

<div class="h-2 w-full" on_drag={(p) => [dispatch.set({ value: Math.round(p.x / p.width * 100) })]} />
```

### Read how far the pointer has moved

Subtract the press point. It needs no scale:

```jsx
const dial = store({ turn: 0 });

<div class="h-2 w-full" on_drag={(p) => { dial.turn = p.x - p.press_x; }} />
```

### Keep the value inside a range

The position runs past the element's edges, so clamp it:

```jsx
const level = Math.max(0, Math.min(100, Math.round(p.x / p.width * 100)));
```

### Send fewer events

Round to a step:

```jsx
const [, dispatch] = useService("~/.config/tauler/bin/volume");

<div class="h-2 w-full" on_drag={(p) => [dispatch.set({ value: Math.round(p.x / p.width * 20) * 5 })]} />
```

## Rules

**Pass a control its value on every run.** A control never holds its value. It shows the
value you pass in, read from the store or service that owns it. A press changes what you
see only once the owner has the new value.

**Give a control one handler.** `on_drag` fires on the press too, so a plain click with no
movement still does something.

**Leave `on_drag` off buttons.** A button needs only `on_click`, which also fires on the
press.

**Clamp the position yourself.** Tauler does not. `p.x` and `p.y` are negative above or
left of the element, and larger than `width` or `height` beyond it.

**Measure from the press point.** There is no speed and no per-movement delta. The two
points are the whole story, so the same gesture gives the same result however fast you
made it.

**Use a `step` to send fewer events.** A drag sends an event only when the value changes
(see [Behaviour](#behaviour)), so a coarser value means fewer events.

**Expect only the newest position to arrive.** A drag sends the newest position, not
every position, and a slow program gets fewer positions. See
[the dispatch Behaviour](/docs/data/dispatch/#behaviour) for the timing.

**Do not count on movement outside X11.** On a desktop, dragging works on X11 only for
now, although the live examples on this site drag in any browser. On Wayland and macOS no
movement is reported, so each control does less:

| control | on Wayland and macOS |
|---|---|
| `<Slider>` | still works as click-to-set |
| `<Knob>` | never turns, because it reads only the movement |
| `<ScrollArea>`, `<ScrollBar>` | cannot be scrolled by dragging |

**Put `on_drag` where a click would land.** The block-level and topmost-element rules for
clicks apply. See [the rules for clicks](/docs/interaction/clicks/#rules).

**Do not rely on a drag for a screen reader.** A screen reader cannot reach `on_drag`.

## Reference

### `on_drag={handler}`

| form | type | what it does |
|---|---|---|
| function | `(p) => events \| undefined` | called on the press and on each movement; the list it returns, if any, is sent (see [Behaviour](#behaviour) for movements that send nothing) |
| array | a list of events | sent on the press; the same list is not sent again on movement |

The handler receives the same pointer `p` as an `on_click` function, **relative to the
element**, in CSS pixels; [Do something on a click](/docs/interaction/clicks/#reference)
lists its fields. During a drag, `p.x` and `p.y` follow the pointer and may lie outside
the element. `p.press_x` and `p.press_y` stay where the button went down. Subtract them to
get how far the drag has come. On the press itself they equal `p.x` and `p.y`.

### Behaviour

- **Before the first value.** The handler runs on the press, before any movement.
- **When it updates.** The layout runs again when the handler changed a store, or when
  the program it dispatched to prints a line that differs from its last one. The drag
  keeps going to the element that was pressed across those runs.
- **During a drag.** A movement whose handler returns the same events as the last ones
  sent in that drag sends nothing.
- **On errors.** A press or movement whose handler throws does nothing. The press is logged,
  and so is the first movement that throws in each drag. A handler that runs too long
  counts as one that throws; see [Do something on a click](/docs/interaction/clicks/#behaviour)
  for the limit.
- **On a reload.** If the layout reloads in the middle of a drag, the drag does nothing
  more until you release the button. A reload that fails leaves the drag going.

## Related

- [Do something on a click](/docs/interaction/clicks/): the two forms of a handler, and
  the pointer's fields.
- [Control components](/docs/components/#control-components): `<Slider>`, `<Knob>` and
  `<ScrollArea>`, and position against displacement.
- [Share state across the layout](/docs/data/shared-stores/) and
  [Offload state to an external program](/docs/data/services/): where a control's value
  lives.
