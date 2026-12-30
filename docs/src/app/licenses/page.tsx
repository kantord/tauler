import type { Metadata } from 'next'
import { SiteFooter, SiteHeader } from '@/components/site/SiteHeader'
import { Wallpaper } from '@/components/site/Wallpaper'
import { licenses, type Licensed } from '@/lib/licenses'

export const metadata: Metadata = {
  title: 'Licenses',
  description: 'The code and fonts Tauler and this site are built from.',
}

// Plain files, not pages, so they are links and not next/link's <Link>.
const TEXTS = '/licenses.txt'
const RUST_NOTICES = '/tauler/COPYRIGHT-library.html'

export default async function Page() {
  const { copied, npm, web, desktop } = await licenses()
  return (
    <>
      <Wallpaper />
      <SiteHeader />
      <div className="mx-auto w-full max-w-page px-6 pt-7 pb-16">
        <main className="tile on">
          <div className="bar">
            <span className="tt">licenses</span>
          </div>
          <article className="art max-w-none">
            <h1 className="h">Licenses</h1>
            <p className="lead">
              Tauler is licensed under MIT or Apache-2.0, at your option. It and
              this site are built from the work below.
            </p>
            <p>
              The full license texts are in <a href={TEXTS}>licenses.txt</a>.
              The Rust standard library has{' '}
              <a href={RUST_NOTICES}>its own notices</a>.
            </p>
            <h2 id="site">Code and fonts copied into this site</h2>
            <ul>
              {copied.map(({ name, url, license, use }) => (
                <li key={name}>
                  <a href={url}>{name}</a> ({license}). {use}
                </li>
              ))}
            </ul>
            <h2 id="npm">npm packages in this site</h2>
            <List items={npm.packages} />
            <h2 id="web">Rust crates in the web version of Tauler</h2>
            <p>The examples on this site run on it.</p>
            <List items={web.crates} />
            <h2 id="desktop">Rust crates in the desktop programs</h2>
            <p>
              Every release download also carries the notices for its own
              program.
            </p>
            <List items={desktop.crates} />
          </article>
        </main>
      </div>
      <SiteFooter />
    </>
  )
}

function List({ items }: { items: Licensed[] }) {
  return (
    <ul className="columns-1 gap-8 text-sm md:columns-2">
      {items.map(({ name, version, license, url }) => (
        <li key={`${name}@${version}`} className="break-inside-avoid">
          <a href={url}>{name}</a> {version} ({license})
        </li>
      ))}
    </ul>
  )
}
