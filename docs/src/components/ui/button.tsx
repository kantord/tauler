/*
 * Copied from shadcn/ui (https://github.com/shadcn-ui/ui) and edited; EDITS.md lists the edits.
 *
 * MIT License
 *
 * Copyright (c) 2023 shadcn
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
 * copies of the Software, and to permit persons to whom the Software is
 * furnished to do so, subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be included in all
 * copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 * AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
 * OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 * SOFTWARE.
 */
import { Button as ButtonPrimitive } from '@base-ui/react/button'
import { cva, type VariantProps } from 'class-variance-authority'
import { cn } from '@/lib/utils'

// shadcn's base-lyra Button (`shadcn add button`), restyled to the site's
// controls: a 2px rule, square corners, 12px uppercase mono with wide
// tracking. Colours come from the shadcn slots in global.css, which point at
// the design-system tokens in global.css. A link that looks like a button takes `buttonVariants()`
// as its className: Base UI's Button forces button semantics on whatever it
// renders, so it must not render an <a>.
const variants = cva(
  "group/button inline-flex shrink-0 cursor-pointer items-center justify-center gap-2 border border-transparent font-mono text-label font-semibold whitespace-nowrap uppercase no-underline outline-none select-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring focus-visible:outline-solid disabled:pointer-events-none disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        default: 'border-input bg-primary text-primary-foreground',
        outline:
          'border-input bg-transparent text-foreground hover:text-orange-ink',
        // A keycap: 4px corners, heavy border, card fill. The "on this page"
        // heading bar below 768px.
        keycap:
          'rounded-key border-input bg-card font-medium tracking-normal text-foreground normal-case hover:text-orange-ink',
        // A site link in the header: the current one has an orange edge under
        // it and bold ink, no fill.
        tab: 'border-0 border-b border-transparent bg-transparent px-1 font-medium text-foreground hover:text-orange-ink aria-[current=page]:border-primary aria-[current=page]:font-bold aria-[current=page]:text-foreground',
        // One half of a two-way switch; the pressed one sits on the page
        // colour with an orange edge under it.
        segment:
          'border-0 border-b border-transparent bg-transparent text-foreground aria-pressed:border-primary aria-pressed:bg-background',
      },
      size: {
        default: 'min-h-10 px-4',
        segment: 'h-8 w-11 p-0',
        tab: 'min-h-10 px-1',
        // A square key.
        icon: 'size-10 font-mono text-base font-bold tracking-normal',
      },
    },
    defaultVariants: {
      variant: 'default',
      size: 'default',
    },
  },
)

/** The classes for a variant and size, merged: `size` and `className` win
 * over the base classes they conflict with (`icon` replaces `text-label`). */
function buttonVariants(props?: Parameters<typeof variants>[0]) {
  return cn(variants(props))
}

function Button({
  className,
  variant = 'default',
  size = 'default',
  ...props
}: Omit<ButtonPrimitive.Props, 'className'> &
  VariantProps<typeof variants> & { className?: string }) {
  return (
    <ButtonPrimitive
      data-slot="button"
      className={buttonVariants({ variant, size, className })}
      {...props}
    />
  )
}

export { Button, buttonVariants }
