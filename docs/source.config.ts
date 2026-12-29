import { defineConfig } from 'fumadocs-mdx/config'
import { remarkDirectiveAdmonition } from 'fumadocs-core/mdx-plugins'
import { rehypeCodeFromHighlighter } from 'fumadocs-core/mdx-plugins/rehype-code.core'
import { createShikiHighlighter } from 'fumadocs-core/highlight/shiki'
import { createHighlighter, type ShikiTransformer } from 'shiki'
import remarkDirective from 'remark-directive'
import { remarkLiteralDirectives } from './src/lib/remark-literal-directives'
import { taulerCodeTheme } from './src/lib/shiki-theme'

// Lets a code panel label itself ("terminal", "jsx") from its language.
const languageClass: ShikiTransformer = {
  code(node) {
    this.addClassToHast(node, `language-${this.options.lang}`)
  },
}

const shikiHighlighter = ({
  transformers,
}: {
  transformers: ShikiTransformer[]
}) =>
  createShikiHighlighter(() => createHighlighter({ themes: [], langs: [] }), {
    // One dark theme: the design's code panels are dark in light mode too.
    themes: { light: taulerCodeTheme, dark: taulerCodeTheme },
    defaultColor: false,
    transformers: [...transformers, languageClass],
  })

export default defineConfig({
  mdxOptions: {
    // `:::caution` / `:::danger[Title]` asides, carried over from Starlight.
    remarkPlugins: [
      remarkDirective,
      // Only container directives are meant; "3:1" in prose must stay text.
      remarkLiteralDirectives,
      [
        remarkDirectiveAdmonition,
        {
          // Starlight's names, which the pages already use.
          types: {
            note: 'info',
            tip: 'success',
            caution: 'warning',
            danger: 'error',
          },
        },
      ],
    ],
    // The palette is a TextMate theme, which Fumadocs' own highlighter cannot
    // read, so code goes through Shiki.
    rehypeCodeOptions: false,
    rehypePlugins: [
      [rehypeCodeFromHighlighter, shikiHighlighter, { tokens: 'html' }],
    ],
  },
})
