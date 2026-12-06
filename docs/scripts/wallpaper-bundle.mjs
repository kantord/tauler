import { createHash } from 'node:crypto'
import { build } from 'esbuild'

/**
 * The wallpaper's own script (src/components/site/wallpaper/script.ts), bundled.
 * Next has no way to emit a script that runs before the app's, so
 * src/app/wallpaper.js/route.ts serves this, and next.config.mjs hashes it into
 * the script's URL (src/components/site/wallpaper/script-url.ts): both call
 * this one function, so the version is the hash of what is served.
 */
export async function bundleWallpaperScript() {
  const development = process.env.NODE_ENV === 'development'
  const { outputFiles } = await build({
    // relative to the docs directory, where next runs; not a new URL(), which
    // Turbopack would take for an asset to copy
    entryPoints: ['src/components/site/wallpaper/script.ts'],
    bundle: true,
    format: 'esm',
    target: 'es2022',
    minify: !development,
    sourcemap: development && 'inline',
    write: false,
  })
  return outputFiles[0].text
}

/** A short digest of the bundle, for the script's URL. */
export async function wallpaperScriptVersion() {
  return createHash('sha256')
    .update(await bundleWallpaperScript())
    .digest('hex')
    .slice(0, 12)
}
