'use client'
import { useEffect, useRef } from 'react'

/** Put inside a scrolling list: scrolls the current page's link into view
 * within it. scrollIntoView() could scroll the page too. */
export function RevealCurrent({ url }: { url: string }) {
  const ref = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    const list = ref.current!.parentElement!
    const link = list.querySelector('[aria-current="page"]')
    if (!link) return
    const outer = list.getBoundingClientRect()
    const inner = link.getBoundingClientRect()
    if (inner.top < outer.top || inner.bottom > outer.bottom)
      list.scrollTop +=
        inner.top - outer.top - (outer.height - inner.height) / 2
  }, [url])
  return <span ref={ref} hidden />
}
