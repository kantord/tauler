import { test, expect } from '@playwright/test'
import type { SearchResultItem } from 'fumadocs-core/search/client'
import { hydrated } from './hydrated'
import { summarise, type Result } from '../src/lib/search-results'

// How raw search hits become the search dialog's rows. Nothing here depends
// on the screen size.
// oxlint-disable-next-line no-empty-pattern
test.beforeEach(({}, testInfo) => {
  test.skip(testInfo.project.name !== 'desktop', 'the same at every size')
})

function hit(
  type: 'page' | 'heading' | 'text',
  url: string,
  text: string,
): SearchResultItem {
  return {
    id: `${type} ${url} ${text}`,
    type,
    url,
    content: text,
    hastContent: { type: 'root', children: [{ type: 'text', value: text }] },
  }
}

const joined = (segments: Result['title'] | undefined) =>
  segments?.map((s) => s.text).join('')

const rows = (results: Result[]) =>
  results.map((r) => ({ url: r.url, snippet: joined(r.snippet) }))

test('a section that matches only in its body text gets its own row', () => {
  const results = summarise(
    [
      hit('page', '/p', 'Page'),
      hit('heading', '/p#alpha', 'Alpha'),
      hit('text', '/p#alpha', 'alpha theme'),
      hit('text', '/p#beta', 'beta theme'),
    ],
    'theme',
  )
  expect(rows(results)).toEqual([
    { url: '/p', snippet: undefined },
    { url: '/p#alpha', snippet: 'alpha theme' },
    { url: '/p#beta', snippet: 'beta theme' },
  ])
})

// A heading an anchor cannot spell: its id drops the dots.
const DOTTED = {
  page: '/docs/develop/screenshots/',
  id: 'render-a-layoutopmdx',
}

test('a section that matches only in its body text is titled with its heading', async ({
  page,
}) => {
  await page.goto(DOTTED.page)
  const heading = (await page.locator(`[id="${DOTTED.id}"]`).innerText()).trim()

  const dialog = page.getByRole('dialog')
  // The shortcut only works once the page has hydrated.
  await hydrated(page)
  await page.keyboard.press('Control+k')
  await expect(dialog).toBeVisible()
  // A word of the section's text that is not in its heading.
  expect(heading).not.toMatch(/split/i)
  await dialog.getByRole('combobox').fill('splits')
  const row = dialog
    .getByRole('option')
    .filter({ hasText: 'The tool splits off the YAML frontmatter' })
  await expect(row).toHaveCount(1)
  await expect(row.getByText(heading, { exact: true })).toBeVisible()
})

test('two body text matches in one section give one row', () => {
  const results = summarise(
    [
      hit('page', '/p', 'Page'),
      hit('text', '/p#beta', 'first theme'),
      hit('text', '/p#beta', 'second theme'),
    ],
    'theme',
  )
  expect(rows(results)).toEqual([
    { url: '/p', snippet: undefined },
    { url: '/p#beta', snippet: 'first theme' },
  ])
})

// Hits within a page are ordered by relevance, so a section's text can arrive
// before its heading.
test('body text listed before its heading shares the heading row', () => {
  const results = summarise(
    [
      hit('page', '/p', 'Page'),
      hit('text', '/p#alpha', 'alpha theme'),
      hit('heading', '/p#alpha', 'Alpha'),
    ],
    'theme',
  )
  expect(rows(results)).toEqual([
    { url: '/p', snippet: undefined },
    { url: '/p#alpha', snippet: 'alpha theme' },
  ])
  expect(joined(results[1].title)).toBe('Alpha')
})

type HastNode = Extract<
  SearchResultItem,
  { hastContent: unknown }
>['hastContent']['children'][number]

type HastChild = Extract<HastNode, { type: 'element' | 'text' }>

const el = (tagName: string, ...children: HastChild[]): HastChild => ({
  type: 'element',
  tagName,
  properties: {},
  children,
})
const txt = (value: string): HastChild => ({ type: 'text', value })

// A table's rows are separate hits, but a snippet is read from the first
// cell it shows: the column headers are not part of the match.
test("a snippet from a table starts with a cell's text, not the column headers", () => {
  const table = el(
    'table',
    el('thead', el('tr', el('th', txt('Setting')), el('th', txt('Meaning')))),
    el(
      'tbody',
      el('tr', el('td', txt('gutter')), el('td', txt('space between tiles'))),
    ),
  )
  const results = summarise(
    [
      hit('page', '/p', 'Page'),
      {
        id: 'text /p#t table',
        type: 'text',
        url: '/p#t',
        content: 'Setting Meaning gutter space between tiles',
        hastContent: { type: 'root', children: [table] },
      },
    ],
    'tiles',
  )
  const text = joined(results.find((r) => r.url === '/p#t')?.snippet) ?? ''
  expect(text).not.toMatch(/Setting|Meaning/)
  expect(text.startsWith('gutter')).toBe(true)
  expect(text).toContain('space between tiles')
})
