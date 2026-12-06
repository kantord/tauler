import { fileURLToPath } from 'node:url'
import { createMDX } from 'fumadocs-mdx/next'
import { wallpaperScriptVersion } from './scripts/wallpaper-bundle.mjs'

const withMDX = createMDX()

// The home room's GLSL ships without its comments (src/components/site/room/room-shader.ts).
const stripGlsl = fileURLToPath(
  new URL('./scripts/strip-glsl-comments.cjs', import.meta.url),
)

/** @type {import('next').NextConfig} */
const config = {
  // A static site on GitHub Pages: no server, every route prerendered.
  output: 'export',
  // `dist/`, not Next's default `out/`: tauler-web-e2e and the Playwright
  // suite serve this directory, and the name predates the move to Next.
  distDir: 'dist',
  // Published links all end in a slash (`/docs/layout-file/`); keep them
  // resolving to `…/index.html` on a static host.
  trailingSlash: true,
  reactStrictMode: true,
  // The wallpaper script's URL carries this (wallpaper/script-url.ts).
  env: { NEXT_PUBLIC_WALLPAPER_VERSION: await wallpaperScriptVersion() },
  images: { unoptimized: true },
  // src/app/wallpaper.js/route.ts runs it, native binary and all.
  serverExternalPackages: ['esbuild'],
  turbopack: {
    rules: {
      '*.glsl': { loaders: [stripGlsl], type: 'raw' },
      '**/site/room/vendor/PathTracingCommon.js': {
        loaders: [stripGlsl],
      },
    },
  },
  pageExtensions: ['mdx', 'md', 'jsx', 'js', 'tsx', 'ts'],
}

export default withMDX(config)
