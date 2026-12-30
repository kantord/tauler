# tauler

A status bar for Linux whose layout is written as a `.jsx` file. The file returns a
tree of `<panel>` nodes; tauler evaluates it on every data tick and renders the result
natively into X11 windows or Wayland layer surfaces.

Data comes from ordinary subprocesses that write to stdout, so anything you can script
can drive the bar. Both the layout and the config are hot-reloaded on save.

📖 **[Documentation](https://kantord.github.io/tauler/)** — including a
[gallery of built-in components](https://tauler.dev/docs/component-reference/).

## Requirements

- Linux, running X11 or Wayland (tauler picks the backend from `WAYLAND_DISPLAY`;
  override with `TAULER_BACKEND=x11` or `TAULER_BACKEND=wayland`)
<!-- renovate: datasource=rust-version depName=rust -->
- Rust 1.101.0 or newer
- fontconfig at runtime — `fc-list` and `fc-match` are used to resolve font families

Build dependencies on Debian/Ubuntu:

```sh
sudo apt-get install -y libwayland-dev libxkbcommon-dev libfontconfig-dev libxcb1-dev pkg-config
```

## Install

```sh
cargo install tauler
```

Optionally, the data source binaries:

```sh
cargo install tauler-i3      # i3/sway workspaces
cargo install tauler-notify  # desktop notifications
```

## Quick start

Write `~/.config/tauler/layout.op.mdx`:

```jsx
---
theme:
  name: tokyonight-night   # a built-in theme — see the Themes page
fonts:
  primary: "Inter"
---
export default function render() {
  const time = useStringStream("/bin/sh", "while true; do date +%H:%M; sleep 1; done");

  return (
    <root>
      <panel anchor="top" height={32} width={ctx.screen_width}>
        <div class="flex h-full w-full items-center justify-end px-3">
          <span class="text-[13px] text-white">{time}</span>
        </div>
      </panel>
    </root>
  );
}
```

Then run `tauler`. Editing the file re-renders the bar immediately — no restart.

The module has to `export default` a render function. `ctx` is injected before each
evaluation and carries `output`, `dpi`, `screen_width` and `screen_height`. Styling
uses Tailwind-style classes in the `class` attribute.

The YAML frontmatter block is optional and holds the theme and font settings. Everything
after the closing `---` is passed through unchanged — it's ordinary JSX, not markdown.

A `~/.config/tauler/layout.jsx` plus a sibling `~/.config/tauler/config.yaml` also still
works, and is used when `layout.op.mdx` doesn't exist.

## Companion crates

| crate | what it does |
|---|---|
| [`tauler-i3`](https://crates.io/crates/tauler-i3) | i3/sway workspace state and click-to-switch |
| [`tauler-aerospace`](https://crates.io/crates/tauler-aerospace) | AeroSpace workspace state and click-to-switch on macOS |
| [`tauler-notify`](https://crates.io/crates/tauler-notify) | a freedesktop notification daemon that feeds the bar |
| [`tauler-screenshot`](https://crates.io/crates/tauler-screenshot) | renders a layout to a vector SVG through the same pipeline as the bar |
| [`tauler-accumulate`](https://crates.io/crates/tauler-accumulate) | buffers a line-oriented stream and re-emits the last N lines as a JSON array, for widgets that need history |
| [`tauler-configgen`](https://crates.io/crates/tauler-configgen) | generates readable JSX components from a config-format schema, so a layout can write config files |
| [`tauler-type-check`](https://crates.io/crates/tauler-type-check) | type-checks a layout and everything it imports, without installing TypeScript |
| [`tauler-ui-macro`](https://crates.io/crates/tauler-ui-macro) | proc macro for writing built-in components in Rust |
| [`taulerbox`](https://kantord.github.io/tauler/docs/develop/taulerbox/) | extremely early and not working yet: a window meant to show a layout's Panels next to a sandboxed desktop |

## The rendering model vs React

tauler uses JSX syntax but the execution model is deliberately simpler than React's.

**React** is incremental: components have local state, effects manage subscriptions, and
re-renders are triggered by state or prop changes. The framework tracks what changed and
re-renders the minimum necessary subtree.

**tauler** is a pure function called on every tick:

```
(all stream values) → UI tree
```

There is no component state, no effects, no virtual DOM diffing, no lifecycle. The
entire render function runs from top to bottom on each tick and produces a fresh layout
tree. This is closer to a spreadsheet than to React.

### Streams replace useState + useEffect

In React you'd subscribe to external data with `useEffect` + `useState`:

```jsx
const [time, setTime] = useState('');
useEffect(() => {
  const id = setInterval(() => setTime(new Date().toISOString()), 1000);
  return () => clearInterval(id);
}, []);
```

In tauler you declare the data source inline and get the latest value synchronously:

```jsx
const time = useStringStream("/usr/bin/bash", "while true; do date; sleep 1; done");
```

The runtime manages the subprocess lifecycle. You never write subscription or cleanup code.

### Joining streams is just closures

In React, sharing data between unrelated parts of the tree requires context providers,
prop drilling, or external state managers.

In tauler, all stream values are computed at the top of the render function and are in
scope everywhere below:

```jsx
const notifications = useJSONStream("...tauler-notify")?.notifications ?? [];
const [i3, dispatch] = useService("...tauler-i3");

// notifications and i3 are both in scope here — no context, no prop drilling
const urgent = notifications.some(n => i3?.workspaces.find(...));
return <WorkspaceList urgent={urgent} />;
```

### When you would need explicit state

The pure-function model cannot express state that persists *across ticks* — for example
"this workspace received a notification since you last visited it." That kind of memory
lives outside the render function: in a `store` the layout declares, or in a service, a
program that holds the state and that the layout reads and dispatches to. See
[Handling dynamic data](https://tauler.dev/docs/data/).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

### Third-party assets

`assets/fonts/inter/InterVariable.ttf` is the [Inter](https://github.com/rsms/inter)
typeface by The Inter Project Authors, licensed under the SIL Open Font License 1.1
(see `assets/fonts/inter/LICENSE.txt`). It is used only to render documentation
screenshots and is not part of the published crates.
