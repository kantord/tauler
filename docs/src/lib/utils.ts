// The `cn` that shadcn/ui's init writes: shadcn's registry components import
// it, and Fumadocs CLI components import it from here (components.json's
// `utils` alias), so both share one class merger.
//
// The merger has to know the design system's own utilities (global.css:
// the type scale and border-heavy / border-thin). Unregistered, it reads
// `text-label` as a colour and `border-thin` as a border colour, and drops
// them next to `text-foreground` or `border-input`.
import { createCn } from 'cn/config'

export const cn = createCn({
  extend: {
    classGroups: {
      'font-size': [{ text: ['caption'] }],
      // The text styles bundle a size and a weight (and more).
      'text-style': [{ text: ['display', 'heading', 'body', 'label', 'code'] }],
      'border-w': [{ border: ['heavy', 'thin'] }],
      'border-w-t': [{ 'border-t': ['heavy', 'thin'] }],
      'border-w-b': [{ 'border-b': ['heavy', 'thin'] }],
      'border-w-l': [{ 'border-l': ['heavy', 'thin'] }],
    },
    // A text style added after a size or `font-semibold` replaces it, and a
    // size after a text style replaces that, as when they were all sizes.
    conflictingClassGroups: {
      'text-style': ['font-size', 'font-weight', 'leading'],
      'font-size': ['text-style'],
    },
  },
})
