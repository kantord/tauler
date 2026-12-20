---
title: Read a value from an external program
description: Run a program and show the latest line it prints.
template: article
---

You want a clock on your panel. The layout only describes what the panel looks like, so it
does not run `date` itself. You name a program that prints the time instead. The layout
gets the latest line the program printed, and gets it again each time that line changes.

A program read this way is a **stream**. Here it is a shell loop that prints the time
every second:

```jsx
export default function render() {
  const time = useStringStream("/bin/sh", `
    while true; do date +"%H:%M:%S"; sleep 1; done
  `);
  return (
    <root>
      <panel id="clock" anchor="top" width={ctx.screen_width} height={32}>
        <div class="px-3 text-foreground">{time}</div>
      </panel>
    </root>
  );
}
```

## How it works

Tauler runs the program and reads what it prints, one line at a time. It keeps one value
for each stream: the latest line. When that value changes, Tauler runs the layout again.

The layout never starts or stops a program. Each run names the programs it reads. Tauler
starts the new ones, keeps the ones named again, and stops the rest.

## Common tasks

### Read JSON

Swap `useStringStream` for `useJSONStream`. It parses each line, so the program can print an object:

```jsx
const now = useJSONStream("/bin/sh", `
  while true; do date +'{"day": "%a", "time": "%H:%M:%S"}'; sleep 1; done
`);

<div class="px-3 text-foreground">{now?.day} {now?.time ?? "…"}</div>
```

### Run a program of your own

Replace the shell script with the path of an executable, and leave the script out. `~/` is your home directory:

```jsx
const weather = useJSONStream("~/.config/tauler/bin/weather");
```

### Use one value in two places

Read the stream at the top of the render function and use the variable below. Two
components that name the same `bin` and `script` also work, and read one running program:

```jsx
const CLOCK = `while true; do date +"%H:%M"; sleep 1; done`;

function Clock() {
  return <div>{useStringStream("/bin/sh", CLOCK)}</div>;
}

function Greeting() {
  const hour = Number(useStringStream("/bin/sh", CLOCK).slice(0, 2));
  return <div>{hour < 12 ? "Good morning" : "Good afternoon"}</div>;
}
```

### Keep the last values

Pipe the script's output through `tauler-accumulate`. The stream becomes an array of the
last lines, oldest first. A clock's past values are of no use, so this reads the load
average instead:

```jsx
const load = useJSONStream("/bin/sh", `
  while :; do cut -d' ' -f1 /proc/loadavg; sleep 1; done | tauler-accumulate -n 60
`) ?? [];

const now  = load.length ? load[load.length - 1] : 0;
const peak = load.length ? Math.max(...load) : 0;
const mean = load.length ? load.reduce((a, b) => a + b, 0) / load.length : 0;
```

### Trim lines before they are kept

`tauler-accumulate` has no filter option. Put `jq` in the pipe in front of it:

```jsx
const recent = useJSONStream("/bin/sh", `
  journalctl -f -o json | jq -c --unbuffered .MESSAGE | tauler-accumulate -n 5
`) ?? [];
```

### Show the last lines in a table

Pass the array to a component as it is. It is an ordinary array:

```jsx
import { DataTable } from "@ui/datatable";

function RecentLogs() {
  const lines = useJSONStream("/bin/sh", `
    journalctl -f -o json --output-fields=MESSAGE,_COMM | tauler-accumulate -n 5
  `) ?? [];

  return (
    <DataTable
      columns={[{ key: "_COMM", label: "UNIT" }, { key: "MESSAGE", label: "MESSAGE" }]}
      rows={[...lines].reverse()}
    />
  );
}
```

## Rules

**Call a `use` function on every run, never inside a branch that sometimes does not
run.** A run that does not name a program stops it. A later run that names it again
starts a new program, and the value stays as it was until that program prints. A program
that holds state, such as [`tauler-notify`](/docs/data/tauler-notify/), loses that state.

**Keep `bin` and `script` the same from run to run.** Together they identify the
program, so two components that name the same pair read one running program. A script
built from a changing value is a new program on every change. Tauler stops the old one.

**Call the `use` functions inside the render function or a component.** A call at the
top level of a file runs once, when the file loads, before any program runs. Tauler never
starts that program, so the value stays empty.

**Guard against the first run.** No line has arrived yet. Write `useJSONStream(...) ?? []`,
or read its fields with `?.`. Write `useStringStream(...) || "…"`: its first value is `""`,
which `??` lets through.

**Print one value per line, and flush it.** Tauler reads lines. A program that buffers
its output shows nothing until the buffer fills or the program exits.

**Keep a value between runs in a store or a program.** A `use` function remembers
nothing. See [the one rule](/docs/data/#follow-the-one-rule).

## Reference

### `useStringStream(bin, script?)`

| argument | type | description |
|---|---|---|
| `bin` | string | The program to run: a path, a name on `PATH`, or a path starting `~/`. |
| `script` | string, optional | Text Tauler saves to a temporary file and passes to `bin` as its one argument. With `/bin/sh` it is a shell script; with another interpreter it is a script in that language. |

Returns the latest line the program printed, as a string without the line ending.

### `useJSONStream(bin, script?)`

The same arguments. Returns the latest line parsed as JSON. The `bin`
`tauler:outputs` reads a [stream Tauler provides](/docs/data/built-in-streams/) and takes no
script.

### `tauler-accumulate -n <count>`

A separate program from the Tauler project (`cargo install tauler-accumulate`). It reads lines and,
for each one, prints a JSON array of the last `count` lines, oldest first.

- The array grows from the first line. It does not wait until it holds `count` values.
- Each line is kept as JSON if it parses, and as a string if it does not. A bare number
  arrives as a number.
- Numbers are written again from their value, so `0.60` comes back as `0.6`. Accumulate
  strings if the exact text matters.
- There is no query or filter option. Filter before it with `jq`, and reshape the array in
  the layout.

```
$ printf '0.41\n0.52\noops\n' | tauler-accumulate -n 2
[0.41]
[0.41,0.52]
[0.52,"oops"]
```

### Behaviour

- **Before the first value.** `useStringStream` returns `""`. `useJSONStream` returns
  `null`.
- **When it updates.** The layout runs again when the latest line differs from the one
  before. A line equal to the last one changes nothing. When several lines arrive
  together, the layout sees the last.
- **When the script changes.** A script Tauler has not run before starts with no value.
  One it ran earlier shows its last value until it prints again.
- **On errors.** A line that is not JSON makes `useJSONStream` return `null` until the
  next line that is. When the program exits, Tauler starts it again. The
  [programs page](/docs/data/programs/#behaviour) gives the timing. The value stays as it was until
  the new program prints. A restarted pipe through `tauler-accumulate` begins with an
  empty window.
- **On a reload.** Saving a layout file that loads stops every program, clears every
  value and starts again from the first run. A save that fails to load, or throws on its
  first run, keeps the old layout running. See
  [A bad edit keeps what you have](/docs/running/#a-bad-edit-keeps-what-you-have).

## Related

- [Handling dynamic data](/docs/data/): the other places a value can live.
- [Offload state to an external program](/docs/data/services/): when the layout must also
  change the value it reads.
- [Streams Tauler provides](/docs/data/built-in-streams/): values that need no program.
- [`<D3Figure>`](/docs/components/#d3figure): drawing a chart from a window of values.
- [Screenshots](/docs/develop/screenshots/): streams do not run in a screenshot.
