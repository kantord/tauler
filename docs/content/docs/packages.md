---
title: Import a component from GitHub
description: Import a shared component straight from a git repository, fetched on first use, pinned by a lockfile and updated on request.
---

You want a component someone else wrote, without copying their code into your layout.
Import it from a public GitHub repository with an `@gh/owner/repo` path. There is no
install step. Such a repository is a **Package**:

```jsx
import { WeatherCard } from "@gh/someone/tauler-weather";

export default function render() {
  return (
    <root>
      <panel id="weather" anchor="top" width={400} height={40}>
        <WeatherCard city="Budapest" />
      </panel>
    </root>
  );
}
```

## Pin a Package with the lockfile

**The first import of a Package pins it.** The first time a layout imports
`@gh/owner/repo`, Tauler clones it and pins it to the commit that is current. It writes
that pin to a lockfile next to the layout file, `tauler-pkg.lock`. Every later run reads
the same pin. Your layout never changes because upstream pushed a new commit.

The lockfile is plain YAML. Commit it to your dotfiles repo alongside `layout.op.mdx`:

```yaml
someone/tauler-weather:
  commit: 4f2a9e1c8b7d3a0e5f6c1b2d9a8e7f6c5b4a3d2e
  development: false
```

## Update a pin [#updating-a-pin]

```
tauler pkg update
```

**A Package moves only when you run this command.** Nothing updates a pin on its own.
The command re-resolves every pinned Package to its repository's current commit. It
clones each pinned Package again, whether or not it changed, and rewrites the lockfile, even when no pin moved.

**`tauler pkg update` does not touch a running Tauler.** The new commit, and any program
it carries, start on the next reload, such as saving the layout file.

## Work on a Package yourself [#working-on-a-package-yourself]

If you maintain `someone/tauler-weather`, a pin to a commit gets in the way. You want
Tauler to use a checkout you can edit. Mark the entry `development: true` by hand:

```yaml
someone/tauler-weather:
  commit: 4f2a9e1c8b7d3a0e5f6c1b2d9a8e7f6c5b4a3d2e
  development: true
```

**Edit the copy in Tauler's cache.** Tauler does not read a clone you made yourself. It
clones the default branch once, under
`~/.cache/tauler/pkg/gh/someone/tauler-weather/development-…`. From then on it leaves
that directory alone. No pin is enforced, and `tauler pkg update` never touches it.

**Push your changes before you move the lockfile or upgrade Tauler.** Either one can make
Tauler start a fresh clone in a new directory.

## Ship a program with a Package [#shipping-a-program-with-a-package]

A Package can carry the program its component runs. Put the program in the repository
next to the component. Name it through `import.meta.dirname`, the directory of the file
that reads it:

```
tauler-volume/
├── index.jsx
├── data/Volume.jsx
└── bin/tauler-volume
```

```jsx
// data/Volume.jsx
export const DEFAULT_BIN = `${import.meta.dirname}/../bin/tauler-volume`;

export function Volume({ bin = DEFAULT_BIN }) {
  const volume = useJSONStream(bin);
  return <span>{volume?.percent ?? "…"}%</span>;
}
```

`import.meta.dirname` points into the Package's checkout: the pinned commit, or your
development clone. So the program always matches the component that runs it.

**Commit the program with its executable bit set.** Run `chmod +x bin/tauler-volume`,
then `git add`. Packages are fetched with `git`, which keeps that bit.

**Give `import.meta.dirname` a fallback if your component must render without a file on
disk.** It is `undefined` there, for example in a browser preview:

```jsx
export const DEFAULT_BIN = import.meta.dirname
  ? `${import.meta.dirname}/../bin/tauler-volume`
  : "~/.local/bin/tauler-volume";
```

## Import only code you trust

**A Package runs with your layout file's full access, `sh` included.** Importing one is
the same decision as pasting its code into your own layout. Only import a Package whose
source you trust.
