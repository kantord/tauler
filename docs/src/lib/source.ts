import { llms, loader } from 'fumadocs-core/source'
import { defineDocs } from 'fumadocs-mdx/macro'

// The published docs: everything a person writing a layout file needs.
const docs = defineDocs({ dir: 'content/docs' })

// Maintainer-only pages (screenshot galleries). Its own collection so it can
// never leak into the published sidebar, search index or llms.txt.
const devtoolsDocs = defineDocs({ dir: 'content/devtools' })

export const source = loader({
  baseUrl: '/docs',
  source: docs.toFumadocsSource(),
})

// Maintainer-only, unlisted: never in the docs sidebar, search or llms.txt.
export const devtools = loader({
  baseUrl: '/devtools',
  source: devtoolsDocs.toFumadocsSource(),
})

export const docsLlms = llms(source, {
  renderPage: async (page) =>
    `# ${page.data.title} (${page.url})\n\n${await page.data.getText('processed')}`,
})

export function getPageMarkdownUrl(page: { slugs: string[] }) {
  const segments = [...page.slugs, 'content.md']
  return { segments, url: `/llms.mdx/docs/${segments.join('/')}` }
}
