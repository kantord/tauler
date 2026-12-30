import { readFile } from 'node:fs/promises'
import { build, type Plugin } from 'esbuild'
import {
  stripGlsl,
  stripGlslLiterals,
} from '../../scripts/strip-glsl-comments.mjs'
import { ROOM_SCRIPT } from '@/components/site/wallpaper/script-url'

/** Drops the comments from the room's GLSL (scripts/strip-glsl-comments.mjs). */
const glslWithoutComments: Plugin = {
  name: 'glsl-without-comments',
  setup({ onLoad }) {
    onLoad({ filter: /\.glsl$/ }, async ({ path }) => ({
      contents: stripGlsl(await readFile(path, 'utf8')),
      loader: 'text',
    }))
    onLoad(
      { filter: /[\\/]room[\\/]vendor[\\/]PathTracingCommon\.js$/ },
      async ({ path }) => ({
        contents: stripGlslLiterals(await readFile(path, 'utf8')),
        loader: 'js',
      }),
    )
  },
}

/**
 * Bundles `entry` (a path from docs/) and responds with it: a script the site
 * serves apart from the app's, which Next has no way to emit. For a static
 * route: `next build` writes it into the export, `next dev` bundles it again
 * on each request (so an edit shows on reload).
 */
export async function siteScript(entry: string): Promise<Response> {
  const development = process.env.NODE_ENV === 'development'
  const { outputFiles } = await build({
    entryPoints: [entry],
    bundle: true,
    // the wallpaper's script fetches the room's, only where it can run
    external: [ROOM_SCRIPT],
    plugins: [glslWithoutComments],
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
