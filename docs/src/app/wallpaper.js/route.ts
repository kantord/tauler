import { build } from 'esbuild'

/**
 * /wallpaper.js: the wallpaper's own script
 * (components/site/wallpaper/script.ts), bundled here because Next has no way
 * to emit a script that runs before the app's. A static route: `next build`
 * writes it into the export, `next dev` bundles it again on each request (so
 * an edit shows on reload).
 */
export const dynamic = 'force-static'

export async function GET() {
  const development = process.env.NODE_ENV === 'development'
  const { outputFiles } = await build({
    entryPoints: ['src/components/site/wallpaper/script.ts'],
    bundle: true,
    format: 'esm',
    target: 'es2022',
    minify: !development,
    sourcemap: development && 'inline',
    write: false,
  })
  return new Response(outputFiles[0].text, {
    headers: { 'content-type': 'text/javascript; charset=utf-8' },
  })
}
