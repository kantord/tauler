---
title: Send events to an external program
description: Make a click do something outside Tauler by sending a line of JSON to a program.
template: article
---

You want a link to these docs on your panel. Drawing it takes one line: a `div` containing
"docs". A click on it does nothing yet, because your render function only describes
what the panel looks like and cannot open a URL itself. So the click hands the job to a program you
write, sending it one line of JSON that names the URL. That line is called an **event**,
and sending it is called a **dispatch**.

The layout:

```jsx
export default function render() {
  const browser = useDispatch("~/.config/tauler/bin/open-url");
  return (
    <root>
      <panel id="links" anchor="top" width={ctx.screen_width} height={32}>
        <div on_click={[browser.open({ url: "https://tauler.dev" })]}>docs</div>
      </panel>
    </root>
  );
}
```

The program, saved as `~/.config/tauler/bin/open-url` and made executable. It needs `jq`,
reads one event per line and reports nothing back. On macOS, write `open` in place of `xdg-open`:

```sh
#!/bin/sh
while read -r event; do
  url=$(printf '%s' "$event" | jq -r 'select(.type == "open") | .url // empty')
  [ -n "$url" ] && xdg-open "$url"
done
```

## How it works

The render function only describes the panel, so the program does the work of opening the URL.
`useDispatch` starts the program and returns an object for building events for it.
`browser.open({ url })` sends nothing. It returns an event addressed to that program,
and a handler such as `on_click` takes a list of them. When the click happens, Tauler
writes each event to its program as one line of JSON:
`{"type":"open","url":"https://tauler.dev"}`. The program gets no word about what caused
the event, and the layout gets no reply. If the program has something to say afterwards,
it prints a new line and the layout reads it: that pairing is a
[service](/docs/data/services/).

## Common tasks

### Write your own program

The program in the example is a template. Three things hold for any program a layout
dispatches to:

- **Save it as an executable file.** `useDispatch` takes a path, not a script, so
  `useDispatch("/bin/sh")` would start a shell that reads the events as its input.
- **Skip the event types it does not know.** The startup event, `{"type":"init",…}`,
  arrives first, and the `select` in the example skips it. See
  [Write a program a layout can control](/docs/data/programs/).
- **Keep calling `useDispatch` on every run.** A run that does not call it stops the
  program, as for a [stream](/docs/data/streams/#rules).

### Send an event with no data

Call the property with no argument, and the event is only its `type`. The program
decides what a type means, and the `open-url` program above knows only `open`, so this
one goes to a program that handles `pause`:

```jsx
const player = useDispatch("~/.config/tauler/bin/player");

<div on_click={[player.pause()]}>pause</div>
// {"type":"pause"}
```

### Send to two programs with one click

A handler is a list, so name an event for each program:

```jsx
const sounds = useDispatch("~/.config/tauler/bin/sounds");

<div on_click={[browser.open({ url: "https://tauler.dev" }), sounds.play({ name: "click" })]}>docs</div>
```

### Send a value that follows the pointer

A function handler builds the event from the pointer, on the press and, on X11, again as the
  pointer moves until you release. Opening a URL has no use for a drag, so this one dispatches to a
program that sets a light level. See
[Build a control that drags](/docs/interaction/drags/):

```jsx
const lights = useDispatch("~/.config/tauler/bin/lights");

<div class="h-full w-full" on_drag={(p) => [lights.setLevel({ level: Math.max(0, Math.min(100, Math.round(p.x / p.width * 100))) })]} />
```

### Ship the program beside the layout file

`import.meta.dirname` is the directory of the file that reads it:

```jsx
const browser = useDispatch(import.meta.dirname + "/bin/open-url");
```

## Rules

**A dispatch gets no reply.** Nothing tells the layout that an event arrived or what it
did. Show the result by reading the program's next line.

**A click is always sent.** Every event a click produces is written to its program, in
the order the clicks happened for that program.

**A drag is throttled per program.** Tauler sends one drag event at a time and holds only
the newest position behind it. It sends the held position when the program prints a line,
or once 40 milliseconds have passed without one, so a program that prints nothing gets at
most about 25 events a second. When the pointer stops and the program stays silent, the
last position can take up to about half a second to arrive. The positions in between are dropped, not queued.

**An event for a program no run has named is dropped.** Tauler logs it and still sends
the other events of the same handler.

## Reference

### `useDispatch(bin, props?)`

| argument | type | description |
|---|---|---|
| `bin` | string | The program to run: a path, a name on `PATH`, or a path starting `~/`. It is run with no arguments, so it cannot take a script. |
| `props` | object, optional | Settings for the program. Tauler includes them in the startup event. When they change, Tauler starts the program again with the new ones. See [Pass settings to the program](/docs/data/services/#pass-settings-to-the-program). |

Returns an object on which every property is a function. `dispatch.name(data?)` returns
an event addressed to `bin`: its `type` is the property name, and the keys of `data` sit
beside it. A `type` key in `data` replaces the property name. The return value goes in
a handler's list. It is plain data, and calling the
function sends nothing.

`useEvents` is the earlier name of `useDispatch`. It still works and is the same function.

### Behaviour

- **Before the first value.** There is no value. `useDispatch` returns its object on the
  first run, and events can be sent as soon as the program has started.
- **When it updates.** It does not. Sending an event does not run the layout again. A
  line the program prints does, as for a stream.
- **On errors.** When the program exits, Tauler starts it again within about half a
  second and sends it a new startup event. If it keeps exiting soon after it starts, the
  wait between restarts grows, up to a few seconds. An event written while it was down is
  lost.
- **On a reload.** Saving the layout file stops the program and starts it again.

## Related

- [Do something on a click](/docs/interaction/clicks/): the handlers that take events.
- [Offload state to an external program](/docs/data/services/): dispatch to a program and
  read it too.
- [Write a program a layout can control](/docs/data/programs/): the same exchange from
  the program's side.
