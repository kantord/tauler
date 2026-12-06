/**
 * The wallpaper's own script, apart from the app's JavaScript, so that a page
 * load draws the wallpaper once its HTML and CSS are in, without waiting for
 * React. The root layout loads it as a module (src/app/layout.tsx; bundled by
 * scripts/wallpaper-bundle.mjs, served by src/app/wallpaper.js/route.ts) and
 * it starts the wallpaper in the page's host. <Wallpaper> import()s the same
 * URL (script-url.ts: the path with a version of the bundle's content, so a
 * cached copy never outlives the script), which the browser fetches and runs
 * once, and takes that wallpaper over: from then on React ends it, and starts
 * any later one.
 *
 * It starts only after the first paint: a module runs before it, and drawing
 * would hold it back (about 100 ms on a slow CPU without a GPU).
 *
 * Nothing the app bundles may import this module, or what it imports, as a
 * value: visitors would download the wallpaper's code twice.
 */
import {
  afterPaint,
  mountPageWallpaper,
  type PageWallpaper,
} from './page-wallpaper'

/** The page's host, until React asks for a wallpaper. */
let waiting = document.querySelector<HTMLElement>('.tauler-wallpaper')
/** The wallpaper started on load, until React asks for one. */
let early: { host: HTMLElement; wallpaper: PageWallpaper } | undefined
void afterPaint().then(() => {
  if (waiting) early = { host: waiting, wallpaper: mountPageWallpaper(waiting) }
})

/**
 * The wallpaper in `host`, the caller's to destroy: the one started on load
 * if it is there, handed over once, or else a new one.
 */
export function adoptPageWallpaper(host: HTMLElement): PageWallpaper {
  const started = early
  waiting = null
  early = undefined
  if (started?.host === host) return started.wallpaper
  // its host left the page before React took it over (a navigation)
  started?.wallpaper.destroy()
  return mountPageWallpaper(host)
}
