import { siteScript } from '@/lib/site-script'

/**
 * /room.js: the home page's room (components/site/room/room.ts), three.js
 * included. The wallpaper's script import()s it, only where the room can run
 * (components/site/wallpaper/page-wallpaper.ts).
 */
export const dynamic = 'force-static'

export function GET() {
  return siteScript('src/components/site/room/room.ts')
}
