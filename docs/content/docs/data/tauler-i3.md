---
title: Show and switch i3 workspaces
description: List the workspaces of an i3 or sway session, switch between them, and keep tiled windows clear of your panels.
template: service
---

You want your panel to list your i3 or sway workspaces and switch to one on a click.
`tauler-i3` prints the workspaces of an i3 or sway session and switches to one when asked.
A layout uses it as a [service](/docs/data/services/).

```jsx
export default function render() {
  const [i3, dispatch] = useService("~/.cargo/bin/tauler-i3");
  return (
    <root>
      <panel id="workspaces" anchor="top" width={ctx.screen_width} height={32}>
        <div class="flex flex-row gap-2 px-2">
          {(i3?.workspaces ?? []).map((ws) => (
            <div class={ws.focused ? "text-foreground" : "text-muted-foreground"}
                 on_click={[dispatch.switchWorkspace({ workspace: ws.name })]}>
              {ws.name}
            </div>
          ))}
        </div>
      </panel>
    </root>
  );
}
```

`i3` is `null` until the first line arrives, so the example falls back to an empty list.

## Install

`tauler-i3` is a program from the Tauler project, installed on its own:

```sh
cargo install tauler-i3
```

The binary lands in `~/.cargo/bin/tauler-i3`.

## State it prints

One JSON object per line:

```json
{
  "workspaces": [
    { "name": "1: web", "focused": true, "urgent": false, "focused_windows": [] }
  ]
}
```

| field | meaning |
|---|---|
| `name` | the workspace name |
| `focused` | `true` for the one workspace that has focus. At most one workspace in the whole session is focused, so a workspace that is visible on another screen reports `false`. |
| `urgent` | the workspace's urgency flag |
| `focused_windows` | window titles on the workspace in i3's focus order: the last focused window comes first, then the rest of its container, then the other containers. Windows without a title are left out. |

- The list holds the workspaces of the screen named in the startup event (see
  [Choose the screen it lists](#choose-the-screen-it-lists)). It follows the order in
  the i3 tree. Workspaces whose name starts with `__` are left out.
- A line is written when i3 reports a workspace or window event, and about once a second
  otherwise. Changes within 50 ms are merged into one line.
- If a refresh fails, that line is skipped and the next refresh tries again.

## Events it accepts

| event | effect |
|---|---|
| `dispatch.switchWorkspace({ workspace: "1: web" })` | focus that workspace |

`tauler-i3` ignores any other event.

## Know which screen it lists [#choose-the-screen-it-lists]

`tauler-i3` reads three keys of [the startup event](/docs/data/programs/#the-startup-event):
`output`, the name of the screen it lists workspaces for, `backend`, and `gaps`. It writes
nothing until the event arrives.

**The list is always the primary screen's workspaces.** A layout cannot get a second
screen's workspaces from this program. Tauler runs one `tauler-i3` for each `bin` path,
however many panels or components name it. The `output` in its startup event is always
the primary screen. Moving the call into a panel on another screen does not change that.

If the `output` in the event is empty, the program lists the workspaces of every screen
and writes no gaps. On Wayland the first event is empty, because the compositor has not
reported its screens yet. When it does, Tauler restarts the program with the primary
screen's name, as on X11.

## Keep tiled windows clear of your panels

To have i3 keep tiled windows clear of your panels, pass the gaps to this program.
[`<I3Layout module="~/.cargo/bin/tauler-i3">`](/docs/layout/#i3layout) computes them from
your panels and sends them for you. To state them yourself, pass them as a setting:

```jsx
const [i3, dispatch] = useService("~/.cargo/bin/tauler-i3", {
  gaps: { left: 300, top: 8 },
});
```

`gaps` is an object with `left`, `right`, `top` and `bottom`, in logical pixels. Every
side is declared by the layout. A side you omit reserves nothing. The values reach i3
unconverted; see [Screen layout](/docs/layout/#a-note-on-units) and
[Doing it by hand](/docs/layout/#doing-it-by-hand).

`tauler-i3` applies the gaps with `gaps <side> current set <px>` for all four sides. It
applies them again:

- when the program starts;
- on every workspace event;
- when the declared `gaps` change.

When `backend` is `"wayland"`, as it is under sway, `tauler-i3` writes no gaps at all. The
compositor already keeps windows clear of an [anchored panel](/docs/backends/#run-on-wayland), and
gaps would reserve the same space a second time.

When the focused workspace is on a different screen than the program's own, it sets all
four sides to `0` instead.

**Gaps reach only the focused workspace.** A workspace that was unfocused when the gaps
changed keeps its old gaps until it is next focused. See
[Gaps only reach the focused workspace](/docs/layout/#gaps-only-reach-the-focused-workspace)
for why, and for the static i3 config alternative.

## Run it under sway

The program finds the IPC socket from `I3SOCK`, then `SWAYSOCK`, then the output of
`i3 --get-socketpath`, then `sway --get-socketpath`. It lists workspaces and switches to
them under sway the same way as under i3.

Under sway, `focused_windows` lists only Xwayland windows. The program counts a node as a
window only if the IPC tree gives it an X11 window id, and native Wayland windows have none.

It writes no [gaps](#keep-tiled-windows-clear-of-your-panels) when Tauler runs on Wayland.

## Read the log when something goes wrong

Problems are logged to stderr, so the JSON lines on stdout stay clean. The log level comes
from `RUST_LOG` and defaults to `info`.

| situation | behaviour |
|---|---|
| No socket path can be found | The program logs an error and exits with status 1. |
| i3 or sway restarts, or the socket goes away | The event connection is retried every second. Requests reconnect and retry once; each request read and write times out after 5 seconds. |
| A refresh fails | The line is skipped and a warning is logged. |
| Setting a gap fails | If i3 cannot be reached, a warning is logged. If i3 refuses the gaps, nothing is logged. Either way, gaps are tried again on the next workspace event. |
| Stdin closes | The program exits with status 0. |

If the program exits, whatever the status, Tauler starts it again with a new startup
event, as it does [for every program](/docs/data/programs/#behaviour). Until the restarted
program writes its first line, the state keeps its last value.

## Related

- [Build a collapsible workspace tree](/docs/tutorials/workspace-tree/): a sidebar that
  groups these workspaces by project, step by step.
- [Offload state to an external program](/docs/data/services/): how a layout reads a
  service and dispatches to it.
- [Screen layout](/docs/layout/): `<I3Layout>`, which sends the gaps for you.
- [macOS](/docs/macos/): `tauler-aerospace` prints the same fields for AeroSpace.
- [Write a program a layout can control](/docs/data/programs/): the startup event this
  program reads, and when Tauler restarts it.
