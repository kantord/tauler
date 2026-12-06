import { bundleWallpaperScript } from '../../../scripts/wallpaper-bundle.mjs'

/**
 * /wallpaper.js: the wallpaper's own script
 * (components/site/wallpaper/script.ts), bundled by
 * scripts/wallpaper-bundle.mjs because Next has no way to emit a script that
 * runs before the app's. A static route: `next build` writes it into the
 * export, `next dev` bundles it again on each request (so an edit shows on
 * reload). The `?v=` in its URL is ignored here; see script-url.ts.
 */
export const dynamic = 'force-static'

export async function GET() {
  return new Response(await bundleWallpaperScript(), {
    headers: { 'content-type': 'text/javascript; charset=utf-8' },
  })
}
