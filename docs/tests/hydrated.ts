import type { Page } from '@playwright/test'

/**
 * Resolves once React has hydrated the page: the server-rendered HTML is
 * clickable before that, but its handlers are not attached, so a click lands
 * on nothing. React tags every DOM node it has hydrated with a
 * `__reactProps$...` property, so this waits until every button on the page
 * has one, then for the effects that follow the commit (global hotkeys, the
 * scroll listeners), which run within a frame.
 *
 * Call it after `goto()`, before the first interaction. No retry loop is
 * needed around the interaction itself.
 */
export async function hydrated(page: Page) {
  await page.waitForFunction(() => {
    const buttons = [...document.querySelectorAll('button')]
    return (
      buttons.length > 0 &&
      buttons.every((button) =>
        Object.keys(button).some((key) => key.startsWith('__reactProps$')),
      )
    )
  })
  await page.evaluate(
    () =>
      new Promise<void>((done) =>
        requestAnimationFrame(() => setTimeout(done)),
      ),
  )
}
