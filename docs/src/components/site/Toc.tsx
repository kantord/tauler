'use client'
import { useItems } from 'fumadocs-ui/components/toc'
import { ChevronDown, List } from 'lucide-react'
import { useEffect, useId, useRef, useState } from 'react'
import { buttonVariants } from '@/components/ui/button'
import { Icon } from '@/components/ui/icon'
import { cn } from '@/lib/utils'

// The solid focus ring, drawn inside the control: the bar and the list rows
// run to the edges of the screen.
const FOCUS =
  'focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring focus-visible:outline-solid'

/** The designed list: a 2px rail on the left, rows that are real links to
 * the headings, sub-headings stepped in, the heading being read bold with
 * the rail turned orange. */
function TocList({
  size,
  onNavigate,
}: {
  size: 'docked' | 'dropdown'
  onNavigate?: () => void
}) {
  const items = useItems()
  // Several headings can be on screen; the first is the one being read.
  const current = items.find((item) => item.active)
  return (
    <ul className="m-0 list-none p-0">
      {items.map((item) => {
        const h = item.original
        const active = item === current
        return (
          <li key={h.url} className="m-0">
            <a
              href={h.url}
              onClick={onNavigate}
              aria-current={active ? 'location' : undefined}
              className={cn(
                // The rows' left borders join into the rail. In the article (the
                // dropdown) a heading's inline code stays plain text.
                '[&_code]:border-0 [&_code]:bg-transparent [&_code]:p-0',
                FOCUS,
                'block truncate border-l border-line pr-2 font-medium text-ink no-underline hover:border-orange hover:text-orange-ink',
                size === 'docked'
                  ? 'text-sm leading-8'
                  : 'text-base leading-10',
                h.depth > 2 ? 'pl-7 font-normal text-ink-muted' : 'pl-3',
                active && 'border-orange font-bold text-ink',
              )}
            >
              {h.title}
            </a>
          </li>
        )
      })}
    </ul>
  )
}

/** The docked "on this page" window (768px and up). */
export function DockedToc() {
  return (
    <nav
      className="min-h-0 overflow-y-auto px-3 pt-2 pb-3"
      aria-label="On this page contents"
    >
      <TocList size="docked" />
    </nav>
  )
}

/**
 * Below 768px, under the page's lead: before it sticks, a keycap button with
 * a popover list over the article, so opening it shifts nothing. Once stuck
 * under the header it is a full-width strip with a progress ring and the
 * heading being read. The bar keeps one fixed height in both states, so
 * sticking moves no content. The negative margins undo the article's padding,
 * so the strip and the list run edge to edge.
 */
export function HeadingBar() {
  const sentinel = useRef<HTMLDivElement>(null)
  const wrap = useRef<HTMLDivElement>(null)
  const button = useRef<HTMLButtonElement>(null)
  const listId = useId()
  const [stuck, setStuck] = useState(false)
  const [open, setOpen] = useState(false)
  const items = useItems()
  const progress =
    (items.findLastIndex((item) => item.active) + 1) / items.length

  useEffect(() => {
    const io = new IntersectionObserver(
      ([entry]) => {
        // Above the observed area, which starts under the header.
        const s =
          !entry.isIntersecting &&
          entry.boundingClientRect.top < (entry.rootBounds?.top ?? 0)
        setStuck(s)
        // The header drops to a 1px line while the bar is stuck.
        document.documentElement.toggleAttribute('data-bar-stuck', s)
      },
      {
        rootMargin: `-${getComputedStyle(document.documentElement).getPropertyValue('--tu-header-stuck-h')} 0px 0px 0px`,
      },
    )
    io.observe(sentinel.current!)
    return () => {
      io.disconnect()
      document.documentElement.removeAttribute('data-bar-stuck')
    }
  }, [])

  useEffect(() => {
    if (!open) return
    const onDown = (e: PointerEvent) => {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false)
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      // Before the list goes, taking the focus with it.
      if (wrap.current?.contains(document.activeElement))
        button.current?.focus()
      setOpen(false)
    }
    document.addEventListener('pointerdown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('pointerdown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [open])

  // None is active until a heading has been on screen.
  const reading = (items.find((item) => item.active) ?? items[0])?.original
    .title
  return (
    <>
      {/* Rendered at every width, or the observer misses a bar that was
          scrolled past before the window narrowed. Out of the flow from 768px,
          so it leaves the margins there alone. */}
      <div
        ref={sentinel}
        aria-hidden="true"
        className="h-px md:absolute md:w-px"
      />
      <div
        ref={wrap}
        // Focus moving elsewhere closes the list. A blur to nowhere does not:
        // Safari blurs that way when a link in the list is clicked.
        onBlur={(e) => {
          if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget))
            setOpen(false)
        }}
        className={cn(
          'sticky top-[var(--tu-header-stuck-h)] z-30 -mx-4 mb-5 h-[42px] md:hidden',
          stuck ? 'border-b border-rule bg-card' : 'px-4',
          stuck && open && 'border-b-thin border-line',
        )}
      >
        <button
          ref={button}
          type="button"
          aria-expanded={open}
          aria-controls={open ? listId : undefined}
          onClick={() => setOpen((o) => !o)}
          className={cn(
            stuck
              ? cn(
                  FOCUS,
                  'flex h-10 w-full cursor-pointer items-center gap-2 px-4 font-mono text-xs font-medium text-ink',
                )
              : buttonVariants({ variant: 'keycap' }),
          )}
        >
          {stuck ? (
            <>
              <svg
                viewBox="0 0 20 20"
                className="size-4 shrink-0 -rotate-90"
                aria-hidden="true"
              >
                <circle
                  cx="10"
                  cy="10"
                  r="8"
                  fill="none"
                  strokeWidth="2.5"
                  className="stroke-line"
                />
                <circle
                  cx="10"
                  cy="10"
                  r="8"
                  fill="none"
                  strokeWidth="2.5"
                  pathLength={1}
                  strokeDasharray={`${progress} 1`}
                  className="stroke-orange"
                />
              </svg>
              <span className="min-w-0 flex-1 truncate text-left">
                {reading}
              </span>
            </>
          ) : (
            <>
              <Icon icon={List} />
              On this page
            </>
          )}
          <Icon icon={ChevronDown} />
        </button>
        {open && (
          <div
            id={listId}
            className="absolute inset-x-0 top-full max-h-[calc(100vh-140px)] overflow-y-auto border-b border-rule bg-card px-4 pt-2 pb-3"
          >
            <TocList size="dropdown" onNavigate={() => setOpen(false)} />
          </div>
        )}
      </div>
    </>
  )
}
