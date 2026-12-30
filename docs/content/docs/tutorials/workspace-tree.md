---
title: Build a collapsible workspace tree
description: Build a sidebar that groups i3 or sway workspaces by project, with groups that open and close.
---

You name your workspaces after what you do in them, such as `tauler:fix-gaps`,
`tauler:review-12` and `docs:landing`, and the flat list has grown too long. This tutorial
builds a left sidebar that shows them as a tree. `tauler` and `docs` become headings, a
click on a heading opens or closes its group, and a click on a task switches to that
workspace:

```
- tauler 2
    fix-gaps
    review-12
+ docs 1
```

You need:

- i3 or sway, with [`tauler-i3`](/docs/data/tauler-i3/#install) installed;
- a [layout file](/docs/layout-file/);
- workspaces named `project:task`. Name them in your i3 or sway config, or rename the
  focused one with `i3-msg 'rename workspace to "tauler:fix-gaps"'` (`swaymsg` on sway).

## Group the workspaces by project

Put these functions in your layout file, above the render function. `Tree` groups the
workspaces by the text before the first colon and keeps the order they arrive in. A name
without a colon goes into a group called `other`:

```jsx
function projectOf(name) {
  const i = name.indexOf(":");
  return i < 0 ? "other" : name.slice(0, i);
}

function taskOf(name) {
  const i = name.indexOf(":");
  return i < 0 ? name : name.slice(i + 1);
}

function Task({ ws, dispatch }) {
  return (
    <div
      class={"py-1 pl-6 pr-2 " + (ws.focused ? "bg-accent text-accent-foreground" : "text-muted-foreground")}
      on_click={[dispatch.switchWorkspace({ workspace: ws.name })]}
    >
      {taskOf(ws.name)}
    </div>
  );
}

function Group({ project, workspaces, dispatch }) {
  return (
    <div class="flex flex-col">
      <div class="px-2 py-1 text-foreground">{project}</div>
      {workspaces.map((ws) => <Task key={ws.name} ws={ws} dispatch={dispatch} />)}
    </div>
  );
}

function Tree({ workspaces, dispatch }) {
  const groups = new Map();
  for (const ws of workspaces) {
    const project = projectOf(ws.name);
    if (!groups.has(project)) groups.set(project, []);
    groups.get(project).push(ws);
  }
  return (
    <div class="flex flex-col">
      {[...groups].map(([project, list]) => (
        <Group key={project} project={project} workspaces={list} dispatch={dispatch} />
      ))}
    </div>
  );
}
```

A click on a task sends `tauler-i3` the full workspace name, not the shortened one on
screen.

## Put the tree in a sidebar

Read the workspaces with [`useService`](/docs/data/services/) and pass them to `Tree`. On
i3, [`<I3Layout>`](/docs/layout/#i3layout) places the sidebar and keeps tiled windows
clear of it:

```jsx
export default function render() {
  const [i3, dispatch] = useService("~/.cargo/bin/tauler-i3");
  return (
    <root>
      <I3Layout module="~/.cargo/bin/tauler-i3">
        <Panel id="sidebar" anchor="left" size={240}>
          <div class="flex flex-col h-full w-full py-2 bg-background">
            <Tree workspaces={i3?.workspaces ?? []} dispatch={dispatch} />
          </div>
        </Panel>
      </I3Layout>
    </root>
  );
}
```

On sway, use a plain `<panel>` with an `anchor` instead, which
[reserves its own space on Wayland](/docs/backends/#run-on-wayland):

```jsx
export default function render() {
  const [i3, dispatch] = useService("~/.cargo/bin/tauler-i3");
  return (
    <root>
      <panel id="sidebar" anchor="left" width={240} height={ctx.screen_height}>
        <div class="flex flex-col h-full w-full py-2 bg-background">
          <Tree workspaces={i3?.workspaces ?? []} dispatch={dispatch} />
        </div>
      </panel>
    </root>
  );
}
```

Save the file. The sidebar shows every group open, and a click on a task switches to that
workspace.

## Make each group open and close

Each group has to remember whether it is open. Give it a
[local store](/docs/data/local-stores/): a store declared inside a component, one for each
`key`. Import `store` at the top of the file, after any frontmatter:

```jsx
import { store } from "tauler";
```

Then replace `Group`:

```jsx
function Group({ project, workspaces, dispatch }) {
  const s = store({ open: true });
  return (
    <div class="flex flex-col">
      <div
        class="flex flex-row gap-2 px-2 py-1 text-foreground"
        on_click={() => { s.open = !s.open; }}
      >
        <div>{s.open ? "-" : "+"}</div>
        <div>{project}</div>
        <div class="text-muted-foreground">{workspaces.length}</div>
      </div>
      {s.open && workspaces.map((ws) => <Task key={ws.name} ws={ws} dispatch={dispatch} />)}
    </div>
  );
}
```

Save the file and click a heading. Its tasks disappear, and a second click brings them
back. `Tree` already gives each `Group` its project as the `key`, so a group stays closed
when another one appears above it.

## Show what a closed group hides

A closed group can hide the focused workspace, or one that wants your attention. Make the
heading say so. It is bright when the group holds the focused workspace, and gets a `!`
when the group holds an urgent one. Replace `Group` once more:

```jsx
function Group({ project, workspaces, dispatch }) {
  const s = store({ open: true });
  const focused = workspaces.some((ws) => ws.focused);
  const urgent = workspaces.some((ws) => ws.urgent);
  return (
    <div class="flex flex-col">
      <div
        class={"flex flex-row gap-2 px-2 py-1 " + (focused ? "text-foreground" : "text-muted-foreground")}
        on_click={() => { s.open = !s.open; }}
      >
        <div>{s.open ? "-" : "+"}</div>
        <div>{project}</div>
        <div class="text-muted-foreground">{workspaces.length}</div>
        {urgent && <div class="text-destructive">!</div>}
      </div>
      {s.open && workspaces.map((ws) => <Task key={ws.name} ws={ws} dispatch={dispatch} />)}
    </div>
  );
}
```

The sidebar is finished.

## Know the limits

- **Closed groups open again when you save the layout file or restart Tauler.** So does a
  group whose last workspace closes, when it comes back. To keep them closed across a
  save, use [a store at the top level of the file](/docs/data/local-stores/#keep-a-value-when-the-component-goes-away).
- **The tree lists one screen.** `tauler-i3` reports
  [the primary screen's workspaces](/docs/data/tauler-i3/#choose-the-screen-it-lists).
- **A tree taller than the sidebar is cut off.** Close some groups, or put the tree in a
  [`<ScrollArea>`](/docs/components/#control-components).
