import type { ReactNode } from 'react'
import { Wallpaper } from '@/components/site/Wallpaper'

// The home page's background is the wallpaper with the path-traced room. The
// page draws its own header and has no footer.
export default function Layout({ children }: { children: ReactNode }) {
  return (
    <>
      <Wallpaper edgeToEdge room />
      {children}
    </>
  )
}
