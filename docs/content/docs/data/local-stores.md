---
title: Encapsulate state in a component
description: Give each copy of a component its own remembered value.
template: article
---

You want a component that remembers something, such as whether it is open, and you want
each copy of it to remember its own value. Declare a store inside the component. Every
place the component is written, each with its own `key`, then gets its own store. A store declared inside a
function is a **local store**.

```jsx
import { store } from "tauler";

function Disclosure({ title, children }) {
  const s = store({ open: false });
  return (
    <div>
      <div on_click={() => { s.open = !s.open; }}>{title}</div>
      {s.open && children}
    </div>
  );
}

export default () => (
  <root>
    <panel id="side" anchor="left" width={240} height={ctx.screen_height}>
      <div class="flex flex-col">
        <Disclosure key="mail" title="Mail"><div>3 unread</div></Disclosure>
        <Disclosure key="calendar" title="Calendar"><div>Nothing today</div></Disclosure>
      </div>
    </panel>
  </root>
);
```

## How it works

A local store is read and written like a [shared store](/docs/data/shared-stores/), and
a write from a handler runs the layout again in the same way. What differs is whose it
is. Tauler names a local store by the components whose code wrote it and by their `key`s.
So two `<Disclosure>` elements with different keys hold two values. A `key` says which
thing an element is: the same key keeps what was there, and a new key is a new thing that
starts over. A store belongs to the component whose code writes `<Disclosure … />`, not
to the element it ends up inside. A function you pass as a prop counts as code of the
component that calls it.

## Common tasks

### Keep a store for each row of a list

The core example writes each `<Disclosure>` by hand; a list writes its rows in a loop.
Give each row a `key`. A row keeps its store when the list is reordered or another row
appears in front of it:

```jsx
{rows.map((row) => <Row key={row.id} row={row} />)}
```

### Write a reusable function that declares a store

Any function can declare a store, not only a component. Assign each call to its own
`const`, and each call has its own store. This needs a second file, so it does not start
from the core example:

```jsx
// lib/toggle.js
import { store } from "tauler";

export function toggle() {
  const s = store({ open: false });
  return { get open() { return s.open; }, flip: () => { s.open = !s.open; } };
}

// components/Menu.jsx
import { toggle } from "../lib/toggle.js";

export function Menu() {
  const menu = toggle();
  const help = toggle();
  return <div on_click={menu.flip}>{menu.open ? "close" : "menu"}</div>;
}
```

### Turn a reusable function into a shared store

Call it through a `const` at the top level of a file. `sidebar` is then one store for
everything that imports it:

```jsx
export const sidebar = toggle();
```

### Keep a value when the component goes away

A local store is gone when its component is not written. Keep what must outlive that in
a store at the top level of a file. The core example has no component that goes away, so
this one uses a drawer:

```jsx
import { store } from "tauler";

const drafts = store({ text: "" });

function Drawer() {
  return <div>{drafts.text}</div>;
}
```

### Start a component over

Change its `key`. The component with the new key starts from its default. Here an editor
starts over for each document it shows:

```jsx
<Editor key={"doc/" + doc.id} doc={doc} />
```

## Rules

### Write the declaration where Tauler can name it

These rules are about where you write `store(...)`. Breaking one fails the load or throws
when the code runs.

**Reach each declaration once per run.** If a run reaches the same declaration twice, the
run throws and the error names the store. Two of one component with no `key` do that. So
do a function called twice without a `const` of its own, and a call in the body of a loop.
When one component writes another more than once, give each its own `key`. Make a
repeated part, such as the body of a loop, a component with a `key`. Give each call of a
function its own `const`.

**Make the declaration the whole value of a `const`.** An `if` around it is fine.

**Give the function it is in a name, and every function around that one.**
`function Row() {…}` or `const Row = () => {…}`. An `export default` function counts as
named. A handler or a `.map()` callback written inline cannot declare a store. Neither can
an `async` function or a generator. These fail the load with the file and the line.

**Declare a component with a store in it, or beneath it, at the top level of its file.**
One defined inside another function throws when it runs.

**Do not destructure the call of a function that declares a store.**
`const { open, flip } = toggle();` throws, at the top level of a file too. Assign the
call to a plain `const` first, then destructure that:
`const menu = toggle(); const { open, flip } = menu;`. A function that declares no store
can be destructured as usual.

**Declare while a component runs.** A function that declares a store throws when a
handler calls it. Declare the store in the component and use it in the handler.

**Do not declare a store in hooks or draw code.** A Unit's hooks and a `<D3Figure>`'s
`draw` cannot declare one. They can read a store their component declared.

### Keep a store from starting over

These rules are about when a store loses its value and starts from its default.

**Write the component, and reach its `store(...)` call, on every run.** A store lasts only
as long as both happen. A component that is not written on a run loses its stores at
once. When a drawer closes or a row leaves the list, what was kept beneath it is gone. It
starts from its default when it comes back. An early `return` above the call drops the
store, the same as not writing the component.

**Keep a row's `key` the same.** A row whose `key` changes loses its store. A new key is
a new thing. A [`<D3Figure>`](/docs/components/#d3figure) follows the same rule: a new
`key` is a new drawing.

**Expect a rename to start stores over.** Renaming starts over what was named after it.
That covers the component, the function that declares the store, the `const`, and the
file. Moving where you write the component into a different component's code does the
same.

**Do not rely on a local store across a restart of Tauler.** It does not survive one. For
that, [write a program](/docs/data/programs/) that saves the state and use it as a
[service](/docs/data/services/).

## Reference

### `store(defaults)` inside a function

| argument | type | description |
|---|---|---|
| `defaults` | object | The value each copy starts with. JSON only. |

Returns the store for this copy of the component. The same function as for a
[shared store](/docs/data/shared-stores/#reference), imported from `"tauler"`.

### `key`

| prop | type | description |
|---|---|---|
| `key` | string or number | Which thing this element is, among the elements one component writes. The component also receives it as a prop. |

### Behaviour

- **Before the first value.** A local store has its default the first time its component
  is written.
- **When it updates.** A write from a handler runs the layout again, once.
- **On errors.** A handler or a run that throws changes no store.
- **On a reload.** It keeps its value when the layout file is saved, as long as the
  first run after the reload writes its component. That first run has no stream values
  yet, because a reload starts every program again. So a component that is only written
  once a stream has a value starts over.

## Related

- [Share state across the layout](/docs/data/shared-stores/): reading, writing and what
  causes a run.
- [`<D3Figure>`](/docs/components/#change-the-key-when-the-drawing-should-change): what
  `key` means for a drawing.
- [Components](/docs/components/#control-components): a reusable component built around a
  control can keep its value in a local store.
