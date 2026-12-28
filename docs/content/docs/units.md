---
title: Make things outside Tauler match your layout
description: Declare things outside Tauler, such as window placement, lights and config files, and let Tauler make the world match.
---

You want Chromium on workspace 1, a light on while you work, or another program's theme to
follow yours. A **Unit** lets your layout declare things like these, outside what Tauler
draws. You say what should be true. Tauler keeps looking at the world and does what it takes.

```jsx
const WindowPlacement = unit({
  key: (a) => a.class,
  value: (a) => a.workspace,
  reconciler: optativeSet({ observe: () => currentPlacement() }),
  updateOne: (a) => moveToWorkspace(a.class, a.workspace),
})

export default function render() {
  return (
    <root>
      <WindowPlacement class="Chromium" workspace={1} />
      <panel id="bar" anchor="top" width={1920} height={32}>…</panel>
    </root>
  )
}
```

Chromium now lives on workspace 1. Drag it somewhere else and it comes back. Open it after
a reboot and it lands where you said. `currentPlacement` and `moveToWorkspace` stand for your
own code. [Keep apps on the right workspace](#keep-apps-on-the-right-workspace) writes both
with i3.

`unit()` returns a component. Each use of it, such as
`<WindowPlacement class="Chromium" workspace={1} />`, declares one **Item**: one thing that
should be true, with one desired value. Items draw nothing.

`unit()` is native-only. Nothing on this page applies to a browser-hosted layout.

## Define the four parts

A Unit has four parts: `key`, `value`, `observe` and the hooks.

**`key` names an Item.** Two Items with the same key are the same thing. The key lets Tauler
match what it sees in the world against what you asked for. A key can be any JSON value, and
two keys match when their text matches: a string as it is, anything else as its JSON. [Compare keys](#compare-keys) lists the edge cases.

**`value` decides "changed".** If the observed value and the declared value differ, the
Item needs an `update`. Return whatever you want to compare: a string, a number, an object.

**`observe` reports what the world actually holds.** It returns an array of objects your
`key` and `value` can read, usually in the same shape you declare Items. This is the only
thing Tauler believes. A hook that says it succeeded proves nothing. The next `observe` does.

**The hooks act.** Each comes in two spellings, and you pick one:

| batch | per Item |
| --- | --- |
| `enter(items)` | `enterOne(item)` |
| `update(pairs)` | `updateOne(item, old)` |
| `exit(items)` | `exitOne(item)` |

The batch form is handed **all** the Items that need that transition. A Unit that talks to
an API can then make one request for ten lights instead of ten requests. Items arrive in the
order the layout declared them. `exit` is the exception: its Items are no longer in the
layout, so they arrive in the order `observe` reported them.

`update`'s batch form gets `{item, old}` pairs, so you can see what the world had before:

```jsx
update: (pairs) => pairs.forEach(({ item, old }) => fade(old.state, item.state)),
```

A hook you define neither spelling of is a transition you are not managing. That is fine
and costs nothing. Defining both spellings is an error; see [Rules](#rules).

## Follow a Sweep

One **Sweep** runs `observe`, compares it against the Items the layout declared, and calls
the hooks the comparison asks for:

| the world | the layout | hook |
| --- | --- | --- |
| absent | declared | `enter` |
| present, different `value` | declared | `update` |
| present | not declared | `exit` |

A batch hook is called on every Sweep, with an empty array when no Item needs that
transition. Check the length before you make a request. A per-Item hook runs only for Items
that need it.

All Units in a layout sweep together, one after another. Then they wait the shortest
`refreshInterval` among them, counted from the end of the last Sweep. A Unit can therefore
be swept more often than its own interval says. Whether the last Sweep changed anything
makes no difference to when the next one runs.

```jsx
const WindowPlacement = unit({
  refreshInterval: 5000, // ms. 5000 is also the default
  …
})
```

That interval is how quickly a change made outside Tauler gets undone, such as you dragging
the window somewhere else. It is also the pace at which a Unit that cannot converge retries
(see [Rules](#rules)).

Sweeps run on their own thread, off the render loop. A slow hook never drops a frame, except
on a reload (see [Behaviour](#behaviour)). It does delay every Unit: a hook that takes forty
seconds makes every Unit converge late, because Units sweep one after another.

## Use the shell inside hooks

The hooks and `observe` run in a second JavaScript runtime, on the reconciler thread. That
runtime has a shell:

```jsx
observe: () => JSON.parse(sh`some-command --json`)
```

`sh`, `read`, `ls`, `exists` and `hash` exist there. They **do not exist** while your layout
is being rendered. A shell command during a render would block Tauler for as long as the
command takes. If you reach for `sh` outside a hook, you get `sh is not defined`.

Your layout file is therefore evaluated in more than one runtime: two, or three if it has a
`<D3Figure>`. Anything at the top level of the file runs once in each.

## Keep apps on the right workspace

i3 can tell you where every window is and can move them. A Unit that keeps apps on the
workspaces you want is then a shell command each way:

```jsx
const WindowPlacement = unit({
  refreshInterval: 5000,

  key: (a) => a.class,
  // A class can hold several windows, so what matters is the set of workspaces it
  // occupies — declaring one number means "all of them, there".
  value: (a) =>
    [...new Set(a.workspaces ?? [a.workspace])].map(Number).sort((x, y) => x - y),

  reconciler: optativeSet({
    observe: () =>
      JSON.parse(sh`timeout 5 i3-msg -t get_tree | jq -c '
        [ recurse(.nodes[]?)
          | select(.type=="workspace") as $ws
          | [ $ws
              | recurse(.nodes[]?, .floating_nodes[]?)
              | select(.window_properties != null)
              | { class: .window_properties.class, num: $ws.num } ]
          | .[] ]
        | group_by(.class)
        | map({ class: .[0].class, workspaces: (map(.num) | unique) })
        | map(select(.class != null))'`),
  }),

  updateOne: (a) => {
    // One string, so `sh` quotes it as one argument whatever the class holds.
    const move = `[class="^${a.class}$"] move --no-auto-back-and-forth to workspace number ${a.workspace}`
    sh`timeout 5 i3-msg ${move} >/dev/null`
  },
})
```

**`value` is a set, not a number.** Five Chromium windows share one class, so one key covers
all of them. If two are on different workspaces, `value` is `[1, 3]`. That differs from the
declared `[1]`, and one `move` consolidates them. Comparing a single workspace number would
have compared an arbitrary one of the five.

**There is no `enterOne`.** An app that is not running is declared but not observed, which
is an `enter`. A Unit that defines no `enter` does not manage that transition. Without this,
quitting Spotify would make Tauler relaunch it five seconds later. A missing hook is a design
decision you can make.

**Both commands run under `timeout 5`.** i3's IPC can fail to answer. Put a deadline on
anything that talks to something else (see [Rules](#rules)).

### Group Items with your own components

`unit()` returns a component, so you can wrap it in components of your own. They need
nothing from Tauler:

```jsx
const App = (p) => p
const Workspace = ({ num, children }) =>
  children.map((app) => <WindowPlacement class={app.class} workspace={num} />)
```

The layout then reads:

```jsx
<root>
  <Workspace num={1}>
    <App class="Chromium" />
    <App class="Slack" />
  </Workspace>

  <Workspace num={10}>
    <App class="Spotify" />
  </Workspace>
</root>
```

`<App>` never becomes an Item. It is an inert `{class: "Chromium"}` that `Workspace` reads
and discards. `Workspace` builds the real Item one line later and copies its own `num` onto
each. There is no prop inheritance and no context. The parent constructs the child
explicitly, so this is two ordinary functions, not a feature.

It also stays **one** Unit. Grouping is a spelling, not a scope. A batch hook still gets
every Item that needs its transition at once, however the layout arranged them.

## Control a light through a network service

Home Assistant's REST API is two calls: `GET /api/states` to see, and
`POST /api/services/light/turn_on` to act. A Unit for a light is therefore short. What it
adds to the workspace example is a secret.

Keep the token out of the process table. Anything passed as an argument is visible to every
process on the machine, and it lands in shell history and logs. A curl config file does
not:

```bash
mkdir -p ~/.config/tauler
install -m 600 /dev/null ~/.config/tauler/hass.curlrc
cat >> ~/.config/tauler/hass.curlrc <<'EOF'
header = "Authorization: Bearer YOUR_LONG_LIVED_TOKEN"
header = "Content-Type: application/json"
EOF
```

Then the Unit:

```jsx
const HASS = 'http://homeassistant.local:8123'
const MINE = ['light.desk', 'light.hall']

const hass = (path, body) =>
  body
    ? sh`curl -sfK "$HOME/.config/tauler/hass.curlrc" -d ${JSON.stringify(body)} ${HASS + path}`
    : sh`curl -sfK "$HOME/.config/tauler/hass.curlrc" ${HASS + path}`

const Light = unit({
  refreshInterval: 5000,

  key: (light) => light.entity,
  value: (light) => light.state,

  reconciler: optativeSet({
    observe: () =>
      JSON.parse(hass('/api/states'))
        .filter((s) => MINE.includes(s.entity_id))
        .map((s) => ({ entity: s.entity_id, state: s.state })),
  }),

  // A light that Home Assistant has never heard of and one whose state is wrong
  // need the same call, so both hooks are the same call.
  enterOne: (light) => apply(light),
  updateOne: (light) => apply(light),
})

function apply(light) {
  hass(`/api/services/light/turn_${light.state === 'on' ? 'on' : 'off'}`, {
    entity_id: light.entity,
  })
}
```

Declare it in the layout:

```jsx
<root>
  <Light entity="light.desk" state={working ? 'on' : 'off'} />
  <panel id="bar" anchor="top" width={1920} height={32}>…</panel>
</root>
```

`MINE` keeps `observe` honest. Without it, every other light in the house shows up as an
Item nobody declared.

There is no `exit`. Dropping `<Light>` from the layout means Tauler stops managing that
light, not that it turns it off. If you want it off, declare it off. Adding an `exit` hook
would change that only some of the time: it does not run when you drop your only `<Light>`
(see [Behaviour](#behaviour)).

## Render a config file [#rendering-a-config-file]

`ConfigFile` turns a path and a `render` function into a Unit. It calls `render()` for the
text that should be on disk, reads the file back to see what is there, and writes it again
when the two disagree.

```jsx
function rasi(sections) {
  return Object.entries(sections)
    .map(([name, props]) =>
      `${name} {\n` +
      Object.entries(props).map(([k, v]) => `    ${k}: ${v};`).join('\n') +
      '\n}'
    )
    .join('\n\n') + '\n'
}

const RofiTheme = ConfigFile({
  path: '/home/you/.config/rofi/tauler.rasi',
  render: () =>
    rasi({
      '*': { 'background-color': '#221F2B', 'text-color': '#E9E4DA' },
      window: { width: '480px' },
    }),
})
```

Declare it in the layout:

```jsx
<root>
  <RofiTheme />
  <panel id="bar" anchor="top" width={1920} height={32}>…</panel>
</root>
```

`render` runs again every Sweep. It can read whatever it wants: a color out of a
[Store](/docs/data/shared-stores/), today's wallpaper, anything the rest of your layout
already reaches. Change what it returns and the next Sweep rewrites `tauler.rasi` to match.

Launch rofi with `rofi -theme ~/.config/rofi/tauler.rasi`. rofi reads its theme fresh on
every launch, so it picks up the new file the next time it opens, with nothing to reload.

### Tell a running program the file changed [#telling-something-the-file-changed]

rofi is the easy case. A target that keeps running, such as a terminal or a notification
daemon, needs to be told. That is what `apply` is for: it runs once, right after every
write, with the path and the text just written.

```jsx
const KittyTheme = ConfigFile({
  path: '/home/you/.config/kitty/theme.conf',
  render: () => kittyConf({ background: '#1B1924', foreground: '#E9E4DA' }),
  apply: () =>
    sh`for s in /tmp/kitty-*; do kitty @ --to unix:$s set-colors --all /home/you/.config/kitty/theme.conf; done`,
})
```

Tauler does not run inside kitty. For this to work, kitty needs remote control turned on
(`allow_remote_control yes` and `listen_on unix:/tmp/kitty` in `kitty.conf`), and the
command needs `--to` pointing at that socket. kitty adds its process ID to the socket name
(`/tmp/kitty-1234`), so the command loops over every running kitty.

`apply` runs only after a write. Only `enter` and `update` write, so `apply` does not run on
a Sweep that changed nothing. A target with nothing to signal, like rofi, omits it.

**A throwing `apply` retries on the next Sweep, even though the file already matches.**
[Read the `ConfigFile` source](#read-the-configfile-source) shows the marker that makes this
work.

### Share one `apply` across several files

Some targets reload several files on one signal. Waybar's `config.jsonc` and `style.css`
both restart the same process. A set of systemd user units all want one `daemon-reload`.
Each `ConfigFile` is its own independent Unit, so nothing coalesces their `apply` calls by
default. Two files changing together can trigger the reload twice, back to back, in the
same Sweep.

`apply` is ordinary JavaScript closed over by `write`, never a serialized Item prop. You can
pass the same closure to more than one `ConfigFile()` call, and it can hold state to skip a
redundant second call:

```jsx
function throttledApply(fn, waitMs = 200) {
  let last = 0
  return (...args) => {
    const now = Date.now()
    if (now - last < waitMs) return
    last = now
    fn(...args)
  }
}

const reloadWaybar = throttledApply(() => sh`pkill -SIGUSR2 waybar`)

const Config = ConfigFile({ path: '~/.config/waybar/config.jsonc', render: () => JSON.stringify({ layer: 'top' }), apply: reloadWaybar })
const Style = ConfigFile({ path: '~/.config/waybar/style.css', render: () => '* { font-size: 13px; }', apply: reloadWaybar })
```

**The target can still read the old second file.** The reload fires right after the first
file is written. The second file lands a few milliseconds later, and its reload is the one
skipped. A target that reloads in the background, as Waybar does on a signal, can read the
old second file.

This is a throttle, not a debounce. There is no `setTimeout` in this runtime, so nothing can
wait for things to go quiet and fire once afterward. The leading-edge check is enough here
because a Sweep runs every Unit's hooks one after another, in one synchronous pass. `Config`
and `Style` drifting together land their `updateOne` hooks a few milliseconds apart in that
same Sweep, and `throttledApply` skips the second `sh` call.

`Config` and `Style` never land on different Sweeps: `ConfigFile` takes no
`refreshInterval`, and all Units sweep together. A change landing in a later Sweep is a
separate event and goes through, as long as Sweeps are more than `waitMs` apart. That holds
at the default 5000 ms `refreshInterval`. It does not hold if any Unit in the layout sweeps
faster than 200 ms.

## Drive a Unit from your layout [#driving-a-unit-from-your-layout]

A Unit reads the same [Stores](/docs/data/shared-stores/) your layout does, so a button can
change what a Unit declares:

```jsx
import { store } from "tauler";

const lights = store({ desk: false });

export default () => (
  <root>
    <Light entity="light.desk" state={lights.desk ? 'on' : 'off'} />
    <panel id="bar" anchor="top" width={1920} height={32}>
      <button on_click={() => { lights.desk = !lights.desk }}>desk</button>
    </panel>
  </root>
);
```

The click writes the Store. The next Sweep sees the new declaration and acts.

You can declare a Unit anywhere in the tree. An Item draws nothing, so declaring one next to
the UI it drives is the natural thing:

```jsx
function DeskLight({ on }) {
  return (
    <>
      <Light entity="light.desk" state={on ? 'on' : 'off'} />
      <button on_click={() => { lights.desk = !lights.desk }}>desk</button>
    </>
  )
}
```

## Debug a Unit

Sweeps log at debug level:

```bash
RUST_LOG=info,tauler::units=debug tauler
```

That gives you one line per Sweep with how many Items entered, updated and exited. Any hook
that threw adds an error with its exception.

## Rules

**Define one spelling of each hook.** Defining both `enter` and `enterOne` is an error.

**Give a batch name a batch hook.** A per-Item hook under the batch name is also an error.
`enter: (light) => …` gets an array. As soon as it reads a property an array lacks, such as
`light.entity`, you are told so:

```
TypeError: `enter` receives an array of Items, not one Item. Did you mean `enterOne`?
```

**Make `observe` report only the Items this Unit manages, or define no hook for the
transitions you do not want.** An `observe` that lists every window on the machine hands
`exit` every window you did not declare. A Unit with no `exit` ignores them.

**Pick a `refreshInterval` short enough to feel immediate and long enough not to hammer
whatever `observe` talks to.** A Unit that can never converge retries at this pace, with no
backoff. It cannot converge when its hook is failing, or when it declares `state: true`
where the world says `"on"`.

**Put a deadline on anything that talks to something else.** A hook that never returns
holds the reconciler thread for the life of the process.

**Keep the expensive things inside hooks.** Anything at the top level of the layout file
runs once in each runtime.

**Never assign to a Store inside a hook.** A Store is read-only inside a hook, because your
layout owns it. A hook that assigns to it throws. If a hook needs to record something, record
it in the world: `observe` is what reads it back.

**Give `exists` and `read` an absolute path.** On their own they are plain filesystem calls
and expand no `~`.

**Let `ConfigFile` own the whole file.** `observe` diffs the whole file against `render()`'s
whole output. A target that rewrites or reformats the same file on its own will fight that
diff; some apps normalize their config on load. The file is then rewritten on every Sweep
that catches the drift. If the target folds its own state into that file, not just
whitespace, each rewrite is data loss, not churn. If a target needs to own part of a file,
give `ConfigFile` a *different* path that the target's own format can `include`.

**Keep a `ConfigFile` under about 128 KiB.** The whole text goes through `sh` as one
command-line argument. The system refuses an argument that long, and the hook throws.

**Pass `mode` to keep a permission on the file.** Without `mode`, every write leaves the
file with the default umask permissions. A permission you set on the file yourself is lost
at the next write.

## Reference

### `unit(spec)`

| field | meaning |
| --- | --- |
| `key(item)` | names an Item; any JSON value (see [Compare keys](#compare-keys)) |
| `value(item)` | what is compared to decide "changed" |
| `reconciler: optativeSet({ observe })` | `observe()` returns an array of what the world holds |
| `refreshInterval` | ms between Sweeps; 5000 by default |
| `enter` / `enterOne`, `update` / `updateOne`, `exit` / `exitOne` | the hooks, one spelling each |

`unit()` returns a component. Each use of the component declares one Item.

### Compare keys

A string key is compared as its plain text, so the string `"1"` and the number `1` are the
same key. Tauler compares whatever `JSON.stringify` does to the value:

- `NaN` and `Infinity` become `null`.
- A `Date` becomes its ISO 8601 string.
- A `Map` or a `Set` becomes `{}`.
- A function or `undefined` inside an object is left out.
- A key that `JSON.stringify` cannot write at all (`undefined`, a function, a `BigInt`, a
  cycle) leaves that Item out of the Sweep, with nothing logged.

A Unit key is not checked the way a [`<D3Figure>` key](/docs/components/#d3figure) is.

### `ConfigFile({ path, render, apply, mode })`

| argument | meaning |
| --- | --- |
| `path` | the file to write; a leading `~/` is expanded to your home directory |
| `render()` | returns the text that should be in the file |
| `apply(path, text)` | optional; runs once right after every write |
| `mode` | optional; an octal string such as `"600"`, the permission every write gives the file |

`ConfigFile` returns a component that takes no props.

### Behaviour

- **On a restart.** Nothing is torn down when Tauler exits or re-execs. The next Sweep after
  it comes back runs `observe`, sees the world as it is, and carries on from there. That is
  the same thing it does on the very first Sweep. A Unit does not need to know whether it
  has run before.
- **On a reload.** When the layout file reloads, Tauler waits for a Sweep in flight to
  finish first. The new layout is drawn once, but nothing updates and no click is handled until that Sweep is done.
- **When an Item leaves the layout.** `exit` runs only for an Item missing from a batch that
  is otherwise still present. A Unit with *zero* Items anywhere in the current render gets
  no batch at all, and nothing calls `observe()` for it to diff against. So `exit` fires
  when you drop *one of several* coexisting `<Light>`s while others remain declared. It does
  not fire when you drop your only `<Light>`. There is currently no hook that fires when a
  whole Unit disappears from the layout.
- **When a `ConfigFile` leaves the layout.** `key: () => path` gives every `ConfigFile()`
  exactly one possible Item, so it has either one Item or none, never one of several. No
  hook ever gets a chance to fire for a dropped `<ConfigFile/>`, and its file stays on disk.
  To find out whether a file is still managed, read the layout file, not the file it wrote.

### Read the `ConfigFile` source

`ConfigFile` is not a new Tauler primitive. It is `unit()`, `optativeSet`, `sh`, `read`,
`exists` and `hash`, every one of them a builtin this page has used, composed once so you do
not have to compose them again for the next file. Its whole body, minus one line at the top
that expands a leading `~/` in `path`:

```jsx
function ConfigFile({ path, render, apply, mode }) {
  const appliedMarker = `${path}.applied`
  function write() {
    const rendered = render()
    if (mode) {
      sh`mkdir -p $(dirname ${path}) && printf '%s' ${rendered} > ${path}.new.$$ && chmod ${mode} ${path}.new.$$ && mv -f ${path}.new.$$ ${path}`
    } else {
      sh`mkdir -p $(dirname ${path}) && printf '%s' ${rendered} > ${path}.new.$$ && mv -f ${path}.new.$$ ${path}`
    }
    if (apply) {
      apply(path, rendered)
      sh`printf '%s' ${hash(rendered)} > ${appliedMarker}`
    }
  }
  const wasApplied = (content) =>
    !apply || (exists(appliedMarker) && read(appliedMarker) === hash(content))
  return unit({
    key: () => path,
    value: (f) =>
      'content' in f
        ? { content: f.content, applied: wasApplied(f.content) }
        : { content: render(), applied: true },
    reconciler: optativeSet({
      observe: () => (exists(path) ? [{ content: read(path) }] : []),
    }),
    enterOne: write,
    updateOne: write,
  })
}
```

**There is no `write` builtin.** `sh`'s tagged template already quotes `${rendered}` as a
single shell argument. `printf '%s' ARG > PATH` then writes it byte for byte, quotes and
newlines included, with what Tauler already ships.

**The write goes to a temp file, then `mv`s into place.** `mv -f` within the same directory
is a `rename(2)`, which is atomic. A reader that opens `path` mid-write always sees either
the whole old file or the whole new one, never a truncated partial write. This matters most
for targets that read `path` fresh on every launch (rofi, mpv), because they are the most
likely to open the file at an arbitrary moment. Two cases are not handled. A watcher keyed
on the file's original inode rather than its path can miss the swap and needs
re-registering; Qt's `QFileSystemWatcher` does this. On an SELinux-enforcing system, the
fresh temp file can pick up a broader label than the file it replaced.

**`mode` is `chmod`'d onto the temp file before the `mv`, not onto `path` after it.** A
hardened permission (`chmod 600` for a file holding a secret) is therefore never briefly
absent at `path` between the rename and a follow-up chmod.

**`value` tells the two sides apart by shape.** `observe` always returns `{content}`. A
declared `<RofiTheme/>` never has that key, because it takes no props. One `value` can then
answer "what does the file hold" for one side and "what should it hold" for the other,
instead of comparing a value against itself.

**The marker makes a throwing `apply` retry.** `observe` only ever reads the file back.
Once the write has landed, the file matches `render()`'s output whether or not `apply`
succeeded afterward. Without more, the next Sweep would see matching content and call it
converged. So right after `apply` returns without throwing, `ConfigFile` writes a small
marker next to `path`, recording a hash of what was applied. `value` folds that marker in
as `applied`, on both sides. A missing or stale marker, because `apply` threw or has not run
yet, makes the two sides compare unequal even when `content` alone matches. `write` and
`apply` then run again next Sweep. This needs no hook the reconciler does not already have.
Without `apply`, the marker is skipped entirely and costs nothing.

**A serialiser is not part of this.** `rasi()` is plain JavaScript from an object to one
format's text. So is `kittyConf()` above, which does not exist: write it the same way. A
different format wants different lines, so `ConfigFile` serialises nothing. It writes
whatever text `render` returns, in any format.

## Related

- [Shared stores](/docs/data/shared-stores/): the state a Unit reads and a button writes.
- [Themes](/docs/themes/): build a config file's colors from `ctx.theme`.
- [Generate a config file from a schema](/docs/develop/config-generation/): `ConfigFile`
  with a schema behind it.
