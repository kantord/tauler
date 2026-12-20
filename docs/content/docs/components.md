---
title: Components
description: The three kinds of component, what tells them apart, and which of the shipped ones is which.
---

A component is a plain JavaScript function that takes props and returns a tree. There is
nothing to register — JSX turns `<Card />` into a function call already. Tauler ships a set
of them as `@ui/*` modules, and the [component reference](/docs/component-reference/) lists
every Display and Control component you import from `@ui/`, with a rendered example.

```jsx
import { Card, CardContent } from "@ui/card";
import { Progress } from "@ui/progress";

<Card>
  <CardContent>
    <Progress value={load} />
  </CardContent>
</Card>
```

What separates components is their **shape**, not where they come from. There are three
kinds:

| kind | draws | takes | ships as |
|---|---|---|---|
| **Data** | nothing | a function as its child, and calls it with data | none; you write them |
| **Display** | its props, as pixels | props | `<Card>`, `<Badge>`, `<Progress>`, `<Table>`, `<DataTable>`, `<Icon>`, `<D3Figure>` |
| **Control** | a value, as pixels — and dispatches events when you touch it | a `value` (`scroll_top` on the scroll pair) and an `on_change` | `<Slider>`, `<Knob>`, `<ScrollArea>`, `<ScrollBar>` |

At most one applies to a component; some things have [no kind](#what-has-no-kind). Where two seem to, Data and Control each win over Display: a component
that hands data to a render prop is a Data component however much frame it draws around the
result, and a component with an `on_change` is a Control whatever else it displays.

## Data components

A Data component draws nothing from its data itself. Its child is a function, and the component's whole job
is to call that function with data and return whatever comes back.

The kind is defined by the shape, not by where the data comes from. A component that only
reshapes what it is given, and hands the result to its child function, is still a Data component. Children always arrive as an array, so take
the function as its first item:

```jsx
import { Progress } from "@ui/progress";

function Peak({ samples, children: [render] }) {
  return render(Math.max(0, ...samples));
}

<Peak samples={load}>
  {peak => <Progress value={peak * 10} />}
</Peak>
```

Because a stream hook can be called in the render function or in any component, a Data component
is never the only way to reach a value — it is a way to scope one. To read a value from
another program, call [`useJSONStream`](/docs/data/streams/) or
[`useService`](/docs/data/services/); neither needs a component.

## Display components

A Display component renders the props it is given and nothing else. Most of what ships is
one: `<Card>` and its parts, `<Badge>`, `<Progress>`, `<Table>` and `<DataTable>`,
`<Icon>`. To draw from data yourself, use a [`<D3Figure>`](#d3figure).

A wrapper that only decorates its children, like `<Card>`, is a Display component too —
wrapping is not a kind of its own. Underneath, every Display component is HTML elements,
and a `class` you give one reaches it the same way it reaches a `<div>` — except
`<DataTable>`, `<TableHeader>`, `<TableBody>` and `<D3Figure>`, which take no `class`; see
[Elements and styling](/docs/elements/).

```jsx
import { Badge } from "@ui/badge";

<Badge variant={failed ? "destructive" : "secondary"}>
  <span>{failed ? "failing" : "passing"}</span>
</Badge>
```

A Display component has no way to react to a click of its own. For that, put an `on_click`
on a block-level element inside it, such as a `<div>` — or reach for a Control.

## Control components

A Control — `<Slider>`, `<Knob>`, `<ScrollArea>` and `<ScrollBar>` are the four that ship —
draws like a Display component and also dispatches events when you press or drag it. It does not
remember what you did. There is no `useState` behind it and it keeps no value of its own: the
value it shows is the value you pass in, read fresh on every tick, and a press only changes
what you see once whatever owns the value — a program or a Store — has said so.

```jsx
import { Slider } from "@ui/slider";

const [audio, dispatch] = useService("~/.config/tauler/bin/volume");

<Slider
  value={audio?.volume ?? 0}
  step={5}
  on_change={v => dispatch.set({ value: v })}
/>
```

The round trip is the whole design. `on_change` builds an event, the event reaches the
`volume` program over stdin, the program changes the volume and prints the new one, and the
next tick renders it. The program is the one written out in
[Offload state to an external program](/docs/data/services/). Nothing is optimistic, and there is never a second answer to "what is
the volume".

That also means a control needs somebody to hold its value. A slider that only filters a
chart on screen has no subprocess to talk to, so it keeps the number in a
[Store](/docs/data/shared-stores/): `on_change` writes it, and the next tick renders it. A
reusable component built around a control can keep that value in
[a Store of its own](/docs/data/local-stores/).

`on_change` takes the new value and returns events — one, or an array of
them, the same shape every [handler](/docs/interaction/clicks/) takes. `<Slider>`
does the arithmetic from `min`, `max` and `step`, so a program receives a number in its own
units and never sees a coordinate. Omit `on_change` and a Control still renders — it is
simply not interactive.

### Position or displacement

`<Slider>` and `<Knob>` read the pointer differently, and the difference is worth knowing
before you write a third.

`<Slider>` reads a **position**: what value is under the pointer. That needs a scale, which
is what `min` and `max` are, and it means pressing a slider jumps it to where you pressed —
which is what a slider should do.

`<Knob>` reads a **displacement**: how far the pointer has turned around the knob's centre since the press. That needs
no scale at all, which is why it has no `min` and no `max`, and it means pressing a knob
anywhere turns it by nothing. It follows your hand instead of jumping to it. Turn it by the rim: a press or drag near the centre is ignored.

```jsx
import { Knob } from "@ui/knob";

const [audio, dispatch] = useService("~/.config/tauler/bin/volume");

<Knob
  value={audio?.balance ?? 0}
  step={5}
  on_change={deg => dispatch.setBalance({ deg })}
/>
```

This assumes a `volume` program that also prints a `balance` and handles `setBalance`; the one in [Offload state to an external program](/docs/data/services/) handles only `set`.

`<Knob>` reports an angle in degrees — 0 points up, and it grows clockwise. The angle wraps
into 0–360, so turning past the top comes round rather than running off the end. It does not
count whole turns; there is no scale for them to mean anything on.

### Dragging

Every shipped Control with an `on_change` is draggable: press and sweep, and the value
follows. On `<ScrollArea>` and `<ScrollBar>` the drag starts on the thumb; pressing the track does nothing. It works the way a slider on a web page works — pressing **captures** the pointer,
so every movement until you let go goes to that control whatever you slide over, even
off the panel.

Nothing else drags unless you ask. Any block-level element can, with `on_drag` — which is how you write
a Control of your own (see [Build a control that drags](/docs/interaction/drags/)):

```jsx
<div class="w-[120px] h-[16px]" on_drag={p => [lights.setLevel({ level: Math.round(p.x / p.width * 100) })]} />
```

`on_drag` fires on the press as well as on every movement after it, so a plain click with no
movement still does something and a control needs only one handler. Leave it off for
buttons: a button needs only `on_click`.

The handler receives the pointer's position **relative to the element**, in CSS pixels:

| field | meaning |
|---|---|
| `p.x`, `p.y` | offset from the top-left of the element's box (for a rotated or scaled element, the box around it). **Negative** above or left of it, and past `width`/`height` beyond it — clamp if you want clamping |
| `p.press_x`, `p.press_y` | where the button went down, in the same coordinates. Subtract to get how far the drag has come; on the press itself it equals `p.x`, `p.y` |
| `p.width`, `p.height` | the element's size on screen; for a rotated or scaled element, the size of the box around it |
| `p.buttons` | bitmask of held buttons, `1` for primary |

There is no speed and no per-event delta — those two points are the whole story, so where
you let go decides the result, not how fast you got there. One exception: a `<Knob>` drag
that ends near the centre keeps the last value it reported, and that depends on how fast
you moved.

Nothing is dispatched when a movement produces the events that were just sent, so a drag
costs one event per change of value, not one per pixel. A coarser `step` on a `<Slider>` or `<Knob>` is what
keeps that number small.

Drag is X11-only for now. On Wayland and macOS no movement is reported, so a slider still
works as click-to-set — and a knob, which has nothing to read but the movement, cannot
turn there. A `<ScrollArea>` or `<ScrollBar>` cannot be scrolled by dragging there either.

## D3Figure

`<D3Figure>` is a Display component you draw yourself, with [d3](https://d3js.org). Its
`draw` function receives an empty `<svg>` of the figure's size and d3 itself, and writes
d3 the way d3's own documentation does: `svg.append(...)`, data joins, scales, shapes,
axes, force layouts.

```jsx
function LoadChart({ samples }) {
  if (!samples.length) return null;
  const width = 240, height = 80;
  return (
    <D3Figure
      key={"load/" + samples.at(-1).t}
      width={width}
      height={height}
      draw={(svg, d3) => {
        const x = d3.scaleTime()
          .domain(d3.extent(samples, d => new Date(d.t * 1000)))
          .range([24, width - 8]);
        const y = d3.scaleLinear()
          .domain([0, d3.max(samples, d => d.v)]).nice()
          .range([height - 18, 4]);
        svg.append("path")
          .datum(samples)
          .attr("fill", "none")
          .attr("stroke", "steelblue")
          .attr("d", d3.line(d => x(new Date(d.t * 1000)), d => y(d.v)));
        svg.append("g")
          .attr("transform", `translate(0,${height - 18})`)
          .attr("color", "gray")
          .call(d3.axisBottom(x).ticks(3));
      }}
    />
  );
}
```

The samples come from a stream, the way any history does. `tauler-accumulate` is a separate program: install it with `cargo install tauler-accumulate` first (see [Streams](/docs/data/streams/)):

```jsx
const load = useJSONStream("/bin/sh", `
  while :; do
    printf '{"t":%s,"v":%s}\\n' "$(date +%s)" "$(cut -d' ' -f1 /proc/loadavg)"
    sleep 5
  done | tauler-accumulate -n 60
`) ?? [];

<LoadChart samples={load} />
```

`<D3Figure>` needs no import. It takes four props, all required:

| prop | type | description |
|---|---|---|
| `key` | string, number, boolean, or a JSON object or array | names this drawing; see below |
| `width` | number | width in logical pixels |
| `height` | number | height in logical pixels |
| `draw` | `(svg, d3, { name }) => void` | draws into `svg` |

`svg` is a d3 selection of an `<svg>` with that `width` and `height`, a `viewBox` of
`0 0 width height` and a `font-family="sans-serif"` attribute. `d3` is d3 7.9.0.

`name` is the name Tauler gives this drawing. It is different for each key and size, so use
it for ids inside the drawing, such as a clip-path's. A string or number key goes into it as written, so keep spaces, quotes and parentheses out of such a key if you use `name` as an id. In a browser, a page has a single DOM, so two
figures that both use a fixed id such as `"clip"` can take each other's.

`width` and `height` must be numbers greater than 0. A string such as `"248"` fails with an
error that names them.

### Change the key when the drawing should change

A figure whose key does not change is not drawn again until the layout reloads, such as when you save it or a file it imports,
its `width` or `height` changes, or it leaves the layout and comes back: Tauler does not run `draw` to see whether its output
changed. Give the figure a new key when what it shows changes,
and the simplest way to get one is to derive it from the data, as `LoadChart` does from its
newest sample. A figure with no `key`, or with `""` as its key, fails with an error that names it.

This is what `key` means everywhere in a layout file: the same key is the same thing, and
a new key is a new thing that starts over. A component with a
[Store of its own](/docs/data/local-stores/) loses it when its
`key` changes, in the same way, if that key is a string or a number; an object or array key on a component does not start its Store over. So keep what must outlast a redraw, such as a zoom level,
in the component around the figure, not in anything the figure's key decides.

A key must follow from what the render sees: the data, the streams and the
[Stores](/docs/data/shared-stores/). A key built from `Math.random()`, `Date.now()`, state kept
at module scope, or a Store value that the render itself changes on every tick is not
drawn on the desktop. Tauler logs a warning the first time after each layout load.

A key can also be an object or an array. Tauler names it by a hash of its JSON, so you can
pass the figure's inputs directly:

```jsx
<D3Figure key={{ samples, theme }} width={240} height={80} draw={...} />
```

Key order matters, because `JSON.stringify` writes keys in the order they were added:
`{ a: 1, b: 2 }` and `{ b: 2, a: 1 }` are two drawings. An object or array key that holds a
function, `undefined`, a symbol, `NaN`, `Infinity` or `-Infinity`, a `BigInt`, a cycle, a
`Date`, an array hole, or an object that is not plain (a `Map`, a `Set`, a class instance)
fails with an error that names where in the key it is. JSON would drop or change such a
value, so two different keys could name the same drawing. A key that is itself a function,
a symbol, a `BigInt`, a `Date` or another object that is not plain fails the same way.

An object key is checked and turned into JSON on every tick, and on the desktop once more
each time the figure is drawn. For 500 rows of 3 fields, that is about 1.5 ms
per figure each time. For large data, a string key you make yourself, such as the newest
timestamp, is cheaper.

The key and the size are the only things Tauler compares. A `draw` that reads anything else still
draws a stale picture when that thing changes.

### What a slow drawing looks like

On the desktop, `draw` runs off Tauler's own loop. A slow drawing shows up a little later;
your layout does not freeze while it is drawn. Until a figure's drawing arrives, the figure
shows the drawing that was in its place before — usually its own previous one — or nothing.

A `draw` that runs longer than 5 seconds is stopped. A `draw` that throws leaves the
previous drawing in place and logs a warning each time it fails.

### Pass the data in

`draw` has no network, no filesystem and no shell. `d3.json` and `d3.csv` cannot fetch
anything. Read the data in the layout file — from a [stream](/docs/data/) — and pass it to
the figure.

Timers never fire, so nothing animates. Transitions do not play. Run a force simulation to
rest with `.tick()` instead of letting it run:

```jsx
const simulation = d3.forceSimulation(nodes)
  .force("link", d3.forceLink(links).id(d => d.id))
  .force("charge", d3.forceManyBody())
  .force("center", d3.forceCenter(width / 2, height / 2))
  .stop();
simulation.tick(300);
```

### SVG in figures

On the desktop, Tauler draws the figure's SVG itself. Shapes, paths, groups, `<use>`,
`<symbol>`, `<switch>`, `<image>`, text with `<tspan>` and `<textPath>`, linear and radial
gradients, patterns, clip paths, masks, markers, filters and `<style>` rules all draw.
`<foreignObject>` draws nothing. An `<image>` draws only from a `data:` URL; an `href` that
names a file or a web address draws nothing.

Text is drawn with the fonts your layout has: `sans-serif` (your `fonts.primary`, if you set
one, or else the font fontconfig picks), `monospace` (the font fontconfig picks), and the families you registered in `fonts.primary` or `fonts.extra` (see
[Fonts](/docs/elements/#fonts)). On a system without fontconfig, such as macOS, `fonts.primary` and the named `fonts.extra` families are not loaded, so every generic family gets the fallback face. A `font-family` list is tried left to right. Text whose
families are all unknown still draws, but in a fallback face, possibly not at the weight
you asked for.

End every `font-family` list with a generic family — `sans-serif`, `serif` or
`monospace` — such as `"JetBrains Mono, monospace"`. The figure's root already sets
`font-family: sans-serif`. On the desktop, `serif` gets the same fallback face as an unknown
family, so prefer `sans-serif` or `monospace`.

### Measure text with `measureText`

On the desktop, `getBBox` and `getComputedTextLength` do not exist, and
`getBoundingClientRect` returns all zeros. Call [`measureText`](/docs/elements/#measure-text-measuretext) instead, in `draw`
or anywhere else in the layout file. Its `width` is the width Tauler draws the text at.

### The first figure downloads d3

The first figure on a machine downloads d3 and linkedom — the projects' own published
files, checked against pinned hashes — into `~/.cache/tauler/d3`. Until the download lands,
figures draw nothing. Every later run uses the cached copy.

On a machine with no network, put the same two files in a directory and point
`TAULER_D3_DIR` at it: `d3.min.js` from the `dist/` folder of npm's `d3@7.9.0` package, and
linkedom 0.18.14's `worker.js`, saved as `linkedom.js`. They are checked against the same
hashes, so any other version is refused.

### d3 outside a figure

A layout file can import d3 for its maths — scales, formats — outside any figure:

```jsx
import * as d3 from "d3";

const percent = d3.format(".0%");
```

Named imports work too. The first such import triggers the same download, and the layout
loads once it lands, like a [Package](/docs/packages/).

### In a browser

On this site's live examples, `draw` runs against a real browser `<svg>` that is not yet in
the page, and the drawing then goes into the page as an inline `<svg>`. `measureText` works
there; `getBBox` and `getComputedTextLength` still measure nothing, because the `<svg>` is not
on screen while `draw` runs. `import "d3"` at the top of
a layout file works too, with d3 7.9.2, a patch release newer than the desktop's 7.9.0.

## What has no kind

Three things in a layout file look like components and are not one of the three:

- **Shell nodes** — `<root>`, `<panel>`, `<wallpaper>`. They are lowercase, describe
  structure rather than content, and never reach the rasterizer. See
  [The layout file](/docs/layout-file/#nodes).
- **`<I3Layout>`** produces shell nodes — the panels it lays out — rather than pixels or
  data, so none of the kinds applies. The same goes for the `<Panel>` and `<Workspaces>`
  declarations inside it. See [Screen layout](/docs/layout/).
- **Units.** `unit()` returns a component, but using one declares something that should be
  true in the world — a window's workspace, a light's state — and draws nothing. See
  [Units](/docs/units/).
