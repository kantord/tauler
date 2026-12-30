import { siteScript } from '@/lib/site-script'

/**
 * /wallpaper.js: the wallpaper's own script
 * (components/site/wallpaper/script.ts), which runs before the app's.
 */
export const dynamic = 'force-static'

export function GET() {
  return siteScript('src/components/site/wallpaper/script.ts')
}
