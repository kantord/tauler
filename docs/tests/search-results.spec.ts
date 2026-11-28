import { test, expect } from '@playwright/test'
import type { SearchResultItem } from 'fumadocs-core/search/client'
import { summarise, type Result } from '../src/lib/search-results'

// How raw search hits become the search dialog's rows. No browser: the same
// answer at every size.
// oxlint-disable-next-line no-empty-pattern
test.beforeEach(({}, testInfo) => {
  test.skip(testInfo.project.name !== 'desktop', 'a pure function')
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
  expect(joined(results[2].title)?.trim()).toBeTruthy()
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
