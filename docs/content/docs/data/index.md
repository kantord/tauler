---
title: Choose where a changing value lives
description: Where a layout's changing values live, the four ways to reach them, and how to pick one.
---

You want your panel to show values that change while Tauler runs: the time, the volume,
whether a drawer is open. A layout file only describes what to draw. Each changing value
lives somewhere else, and the layout reads it from there. This page shows the two places
a value can live and helps you pick one of four ways to reach it.

## Understand the model

A layout is a function. Tauler runs it again whenever a value it reads changes, and draws
what it returns. Other pages call one run a tick. A variable declared inside the function
starts over on every run. One declared at the top of the file lasts until the file
reloads, but changing it causes no run.

So state lives in one of two places:

- **In another program.** Tauler runs the program for you and passes lines between it and
  the layout, the way a web page and a worker pass `postMessage` data. The program prints
  lines of text or JSON, and receives events as lines of JSON. It can be a shell loop, a
  script in any language, or one that ships with Tauler.
- **In the layout.** You declare an object that Tauler keeps for you between runs.

## Choose one

1. The value exists outside Tauler (the time, the CPU load, a file) and you only show it.
   [Read it as a stream](/docs/data/streams/).
2. A click must cause something outside Tauler, and there is nothing to show afterwards.
   [Dispatch an event](/docs/data/dispatch/).
3. You show a value and also change it, and other programs can change it too (the volume,
   the focused workspace). [Use a service](/docs/data/services/).
4. The value matters only to the layout (an open drawer, a selected tab).
   Keep it in a [shared store](/docs/data/shared-stores/), or in a
   [local store](/docs/data/local-stores/) when each copy of a component needs its own.
5. The value must survive a restart of Tauler. A store does not. So
   [write a program](/docs/data/programs/) that saves it, and use it as a service.

## Look up the names

| State lives in | The layout | Name | You call |
|---|---|---|---|
| another program | reads it | **Stream** | [`useStringStream`, `useJSONStream`](/docs/data/streams/) |
| another program | sends to it | no noun: you **dispatch** an **event** | [`useDispatch`](/docs/data/dispatch/) |
| another program | reads it and sends to it | **Service** | [`useService`](/docs/data/services/) |
| the layout | reads and writes it | **Store** | [`store`](/docs/data/shared-stores/) |

A **subprocess** is a program Tauler runs for a layout. What the table cannot hold:

- **A stream's value is the latest line it printed.** Tauler also provides
  [one stream of its own](/docs/data/built-in-streams/), the connected screens.
- **An event is an object with a `type`,** such as `{ type: "open", url }`. The subprocess
  receives it as one line of JSON.
- **A service holds state for you, outside Tauler.**
  `const [state, dispatch] = useService(bin)` has the shape of React's
  `const [state, dispatch] = useReducer(...)`, with the reducer in another program.
- **Where you declare a store decides who shares it.** A
  [shared store](/docs/data/shared-stores/) is declared at the top level of a file. A
  [local store](/docs/data/local-stores/) is declared inside a component, and each place
  the component is written gets its own. When one component writes another more than
  once, give each a `key`.

## Follow the one rule

**Do not keep state in a plain variable.** One inside the render function starts over on
every run. One at the top of the file causes no run when you change it. The rest follows:

- The `use` functions are not React's hooks. There are no per-component state slots, no
  effects and no dependency arrays. Each call says "this run uses that program", and a
  call that reads returns the program's latest value.
- A program is started when a run asks for it and stopped when a run no longer does, so
  the calls must not come and go. See
  [the rule on the streams page](/docs/data/streams/#rules).
- Read every value at the top of the render function, so it is in scope everywhere
  below. Two parts of the tree share a value by reading the same variable.
- What must be remembered goes in a store or in a program.

## Related

- [Do something on a click](/docs/interaction/clicks/): handlers are where events are
  dispatched and stores are written.
- [The layout file](/docs/layout-file/#ctx): `ctx`, the screen size and theme Tauler
  sets when the layout loads.
- [Screenshots](/docs/develop/screenshots/): streams do not run in a screenshot.
