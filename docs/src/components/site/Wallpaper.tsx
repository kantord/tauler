'use client'
import { useEffect, useRef } from 'react'
import { cn } from '@/lib/utils'
import type { PageWallpaper } from './wallpaper/page-wallpaper'
import { WALLPAPER_SCRIPT } from './wallpaper/script-url'

/**
 * The host's content as React sees it: the wallpaper script's to fill, before
 * React hydrates too, so React neither compares nor touches it. One object,
 * because React sets innerHTML again for a new one.
 */
const SCRIPTS_OWN = { __html: '' }

/**
 * The dithered wallpaper behind every page. It shows only where no window
 * covers it: the gaps between tiles.
 *
 * It is anchored to the page and scrolls with it: the host covers the whole
 * page (the body is positioned, see src/app/layout.tsx) and
 * wallpaper/page-wallpaper.ts keeps a window-sized canvas drawn where the
 * window is, by a WebGL shader or, without WebGL 2, by the wallpaper module
 * (src/lib/wallpaper) on the CPU. It re-renders on a theme switch by itself
 * (next-themes puts `.dark` on <html>).
 *
 * On a page load it is drawn before React is there, by its own script
 * (wallpaper/script.ts), and this component takes it over once hydrated.
 *
 * `room` adds the path-traced room over the bottom of the first screen,
 * drawn with the wallpaper as one image where the GPU allows, its code
 * fetched only there, only once React has hydrated and only after the
 * wallpaper's first paint (see page-wallpaper.ts); `edgeToEdge` drops the
 * scrollbar gutter the site otherwise reserves (see global.css), so the two
 * run to the window's right edge: the body stops at the gutter.
 */
export function Wallpaper({
  edgeToEdge = false,
  room = false,
  phoneBand = false,
}: {
  edgeToEdge?: boolean
  room?: boolean
  /** Below 768px, paint only a short band at the top that fades out, and
   * leave the page its flat colour below it. */
  phoneBand?: boolean
}) {
  const host = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const abort = new AbortController()
    let wallpaper: PageWallpaper | undefined
    // the browser's own import(), of the script the page has loaded already
    void import(/* turbopackIgnore: true */ WALLPAPER_SCRIPT).then(
      ({ adoptPageWallpaper }: typeof import('./wallpaper/script')) => {
        if (abort.signal.aborted || !host.current) return
        wallpaper = adoptPageWallpaper(host.current)
        // the room is the app's code, so only React can add it
        if (room) wallpaper.addRoom(() => import('./room/room'))
      },
    )
    return () => {
      abort.abort()
      wallpaper?.destroy()
    }
  }, [room])
  return (
    <div
      ref={host}
      aria-hidden="true"
      data-edge-to-edge={edgeToEdge || undefined}
      data-with-room={room || undefined}
      // the script may have added its canvas and data attributes already
      suppressHydrationWarning
      dangerouslySetInnerHTML={SCRIPTS_OWN}
      className={cn(
        'tauler-wallpaper pointer-events-none absolute inset-0 -z-10 overflow-hidden',
        phoneBand && 'tu-wall-band',
      )}
    />
  )
}
