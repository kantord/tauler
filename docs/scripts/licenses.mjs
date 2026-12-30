// Collects what the licenses page (/licenses/, /licenses.txt) shows: the npm packages, fonts
// and copied code this site is built from, and the Rust crates in the web version of tauler and
// in the desktop programs. Writes .tauler/licenses.json. `just docs` runs it, because the crates
// come from cargo and next build should not need a Rust toolchain.
//
// The npm list is everything the site's dependencies pull in, not what a bundler kept, so it
// names some packages no page loads. BUILD_ONLY drops the ones that never reach the browser.
import { execFileSync } from 'node:child_process'
import {
  copyFileSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const docs = fileURLToPath(new URL('..', import.meta.url))
const repo = join(docs, '..')
const run = (command, args, cwd) =>
  execFileSync(command, args, {
    cwd,
    encoding: 'utf8',
    maxBuffer: 256 * 1024 * 1024,
  })

const DESKTOP_PROGRAMS = [
  'tauler',
  'taulerbox',
  'tauler-screenshot',
  'tauler-notify',
  'tauler-i3',
  'tauler-aerospace',
  'tauler-accumulate',
]
const crates = (target, ...programs) =>
  JSON.parse(
    run(
      'python3',
      ['scripts/third-party-notices.py', '--json', target, ...programs],
      repo,
    ),
  )

// Image resizing and browser-support data that `next build` uses.
const BUILD_ONLY =
  /^(sharp|detect-libc|caniuse-lite|baseline-browser-mapping)$|^@img\//
const LICENSE_FILE = /^(un)?licen[cs]e|^copying|^notice/i

/** For a package that ships no license file: the MIT text, naming its author. */
function standardText({ name, license, author }) {
  if (license !== 'MIT') {
    throw new Error(`${name} (${license}) ships no license file`)
  }
  const mit = readFileSync(join(repo, 'LICENSE-MIT'), 'utf8').trim()
  return mit.replace(
    /^Copyright .*$/m,
    () => `Copyright (c) ${author ?? `the ${name} authors`}`,
  )
}

function npmPackages() {
  const byLicense = JSON.parse(
    run('pnpm', ['licenses', 'list', '--prod', '--json'], docs),
  )
  const packages = []
  const texts = new Map()
  for (const entry of Object.values(byLicense).flat()) {
    if (BUILD_ONLY.test(entry.name)) continue
    for (const [i, version] of entry.versions.entries()) {
      const user = `${entry.name} ${version}`
      packages.push({
        name: entry.name,
        version,
        license: entry.license,
        url: `https://www.npmjs.com/package/${entry.name}/v/${version}`,
      })
      const dir = entry.paths[i]
      const found = readdirSync(dir)
        .filter((f) => LICENSE_FILE.test(f))
        .map((f) => readFileSync(join(dir, f), 'utf8').trim())
      if (!found.length) found.push(standardText(entry))
      for (const text of found) {
        const key = text.replace(/\s+/g, ' ')
        if (!texts.has(key)) texts.set(key, { text, users: [] })
        texts.get(key).users.push(user)
      }
    }
  }
  packages.sort((a, b) => a.name.localeCompare(b.name))
  return { packages, texts: [...texts.values()] }
}

/** The notice at the top of a file copied from shadcn/ui, without the comment marks. */
function shadcnNotice() {
  const source = readFileSync(
    join(docs, 'src/components/ui/button.tsx'),
    'utf8',
  )
  const comment = source.slice(0, source.indexOf('*/')).replace(/^ \* ?/gm, '')
  const start = comment.indexOf('MIT License')
  if (start < 0) throw new Error('button.tsx has lost the shadcn/ui notice')
  return comment.slice(start).trim()
}

const copied = [
  {
    name: 'shadcn/ui',
    use: 'The button and callout components, edited.',
    license: 'MIT',
    url: 'https://github.com/shadcn-ui/ui',
    text: shadcnNotice(),
  },
  {
    name: 'THREE.js PathTracing Renderer',
    use: 'The renderer behind the room on the home page, by Erich Loftis.',
    license: 'CC0-1.0',
    url: 'https://github.com/erichlof/THREE.js-PathTracing-Renderer',
    text: readFileSync(
      join(docs, 'src/components/site/room/vendor/LICENSE'),
      'utf8',
    ).trim(),
  },
  {
    name: 'Tailwind CSS',
    use: 'The base styles and utility classes in the stylesheets.',
    license: 'MIT',
    url: 'https://github.com/tailwindlabs/tailwindcss',
    text: readFileSync(
      join(docs, 'node_modules/tailwindcss/LICENSE'),
      'utf8',
    ).trim(),
  },
  {
    name: 'Inter',
    use: 'The font inside the example panels.',
    license: 'OFL-1.1',
    url: 'https://github.com/rsms/inter',
    text: readFileSync(
      join(repo, 'assets/fonts/inter/LICENSE.txt'),
      'utf8',
    ).trim(),
  },
]

mkdirSync(join(docs, '.tauler'), { recursive: true })
writeFileSync(
  join(docs, '.tauler/licenses.json'),
  JSON.stringify({
    copied,
    npm: npmPackages(),
    web: crates('wasm32-unknown-unknown', 'tauler-web'),
    desktop: crates('x86_64-unknown-linux-gnu', ...DESKTOP_PROGRAMS),
  }),
)

const sysroot = run('rustc', ['--print', 'sysroot'], repo).trim()
mkdirSync(join(docs, 'public/tauler'), { recursive: true })
copyFileSync(
  join(sysroot, 'share/doc/rust/COPYRIGHT-library.html'),
  join(docs, 'public/tauler/COPYRIGHT-library.html'),
)
console.log('wrote .tauler/licenses.json')
