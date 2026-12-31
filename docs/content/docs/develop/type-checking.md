---
title: Find mistakes before you load a layout
description: Check a layout file and everything it imports for mistyped hooks, props and components.
---

You mistype a prop, and the panel comes up without it. `tauler-type-check` finds that kind of
mistake without running the layout. It knows every hook, element and built-in component, and
which props each one takes.

```sh
cargo install tauler-type-check
tauler-type-check
```

You do not need TypeScript or Node, and you do not add types to your layout.

## Read the output

This layout has two mistakes:

```jsx
import { Progress } from "@ui/progress";

export default function render() {
  const cpu = useJsonStream("cpu-usage");
  return (
    <root>
      <panel id="bar" anchor="top" width={800} height={32}>
        <Progress valeu={cpu} />
      </panel>
    </root>
  );
}
```

Each one is reported with its file, line and column:

```
layout.op.mdx(4,15): error TS2552: Cannot find name 'useJsonStream'. Did you mean 'useJSONStream'?
layout.op.mdx(8,19): error TS2322: Type '{ valeu: any; }' is not assignable to type 'IntrinsicAttributes & { value: number; color?: string; class?: string; } & {}'.
  Property 'valeu' does not exist on type 'IntrinsicAttributes & { value: number; color?: string; class?: string; } & {}'. Did you mean 'value'?
```

The exit code is 0 when there is nothing to report, so the command also works in a Git hook
or in CI.

## Choose what to check

Without an argument, the command checks the layout in `~/.config/tauler`. Name a file or a
directory to check another one:

```sh
tauler-type-check ~/dotfiles/tauler
```

It follows imports. The layout file and every `.jsx` file are checked. A plain `.js` helper is
not, because ordinary JavaScript often breaks TypeScript's rules without being wrong. To
check a helper too, put this comment at its top:

```js
// @ts-check
```

What a stream returns can be anything, so a mistyped field of its data is not found.

## Complete names in your editor

```sh
tauler-type-check --write-types
```

This writes `tauler.d.ts` next to the layout file, and a `jsconfig.json` unless you have an
editor config there already. An editor with TypeScript support then completes hooks, elements
and components in your `.jsx` files. It does not do so in `layout.op.mdx` itself.

Run the command again after you update Tauler.
