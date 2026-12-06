import { test, expect, type Page } from '@playwright/test'
import { hydrated } from './hydrated'

// How the docs chrome (header, contents, article, "on this page") lays out
// below and above the 768px breakpoint. Below it the contents live in a
// drawer opened from a header menu button and "on this page" is a heading
// bar that sticks under the header; from 768px the contents are docked
// beside the article and there is no menu button.
//
// A long page with many headings, so there is something to scroll past.
const PAGE = '/docs/layout-file/'
// A page whose headings are far apart, so that only one is near the top of the
// screen at a time.
const THEMES = '/docs/themes/'
const LATER = { id: 'writing-a-theme-file', text: 'Writing a theme file' }

/** The heading bar's button, whatever it is called: once stuck it is named
 * after the heading being read, not "On this page". */
const headingBar = (page: Page) =>
  page.getByRole('article').locator('button[aria-expanded]').first()

/** The links in the heading bar's open list. */
const headingRows = (page: Page) => page.locator('article li a[href^="#"]')

const scrollY = (page: Page) => page.evaluate(() => window.scrollY)

const topOf = (page: Page, id: string) =>
  page.locator(`[id="${id}"]`).evaluate((el) => el.getBoundingClientRect().top)

/** Scrolls with the mouse wheel, one `step` at a time as a reader does, until
 * `done`. */
async function wheelDown(
  page: Page,
  step: number,
  done: () => Promise<boolean>,
) {
  const { width, height } = page.viewportSize()!
  await page.mouse.move(width / 2, height / 2)
  for (let i = 0; i < 300 && !(await done()); i++) {
    await page.mouse.wheel(0, step)
    await page.waitForTimeout(40)
  }
  expect(await done()).toBe(true)
}

/** [left, top, width] of the heading bar's button, in whole pixels. */
async function barPlace(page: Page) {
  const box = (await headingBar(page).boundingBox())!
  return [box.x, box.y, box.width].map(Math.round)
}

/** The width of the screen less its scrollbar gutter: what a full-width
 * element spans. */
const screenWidth = async (page: Page) =>
  Math.round((await page.getByRole('banner').boundingBox())!.width)

/** Opens the search dialog from the keyboard. */
async function openSearch(page: Page) {
  const dialog = page.getByRole('dialog')
  // The shortcut only works once the page has hydrated.
  await hydrated(page)
  await page.keyboard.press('Control+k')
  await expect(dialog).toBeVisible()
  return dialog
}

// Viewport is set per test, independent of the project's own.
// oxlint-disable-next-line no-empty-pattern
test.beforeEach(({}, testInfo) => {
  test.skip(
    testInfo.project.name !== 'desktop',
    'viewport is set explicitly per test',
  )
})

test.describe('390px', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto(PAGE)
    await hydrated(page)
  })

  test('the contents are not stacked above the article', async ({ page }) => {
    const header = await page.getByRole('banner').boundingBox()
    const article = await page.getByRole('article').boundingBox()
    expect(header).not.toBeNull()
    expect(article).not.toBeNull()
    // A stacked sidebar would push the article a full screen down.
    expect(article!.y).toBeLessThan(header!.y + header!.height + 300)
    await expect(page.getByRole('navigation', { name: 'Docs' })).toBeHidden()
  })

  test('the menu button opens a drawer with the contents groups', async ({
    page,
  }) => {
    const header = page.getByRole('banner')
    const menu = header.getByRole('button', { name: 'Open menu' })
    await expect(menu).toBeVisible()
    const menuBox = (await menu.boundingBox())!
    // Right end of the header.
    const headerBox = (await header.boundingBox())!
    expect(menuBox.x + menuBox.width).toBeGreaterThanOrEqual(
      headerBox.x + headerBox.width - 24,
    )

    await menu.click()

    const drawer = page.getByRole('dialog')
    await expect(drawer).toBeVisible()
    const docs = drawer.getByRole('navigation', { name: 'Docs' })
    await expect(docs).toBeVisible()
    await expect(docs.getByText('Guide', { exact: true })).toBeVisible()
    await expect(
      docs.getByRole('link', { name: 'The layout file' }),
    ).toBeVisible()

    // The header stays visible behind the scrim and is not covered by the
    // drawer: the logo is still left of it. (Plain locators: an open modal
    // hides the page behind it from the accessibility tree, as it should.)
    await expect(page.locator('header')).toBeVisible()
    const logo = (await page
      .locator('header a[aria-label="tauler, home"]')
      .boundingBox())!
    const drawerBox = (await drawer.boundingBox())!
    expect(drawerBox.x).toBeGreaterThan(logo.x + logo.width)
  })

  test('"on this page" starts below the title and lead', async ({ page }) => {
    const lead = (await page.locator('article .lead').boundingBox())!
    const bar = (await page
      .getByRole('button', { name: 'On this page' })
      .boundingBox())!
    expect(bar.y).toBeGreaterThanOrEqual(lead.y + lead.height)
  })

  test('the search dialog sits 12px from the screen edges', async ({
    page,
  }) => {
    await page.getByRole('button', { name: /search/i }).click()
    const dialog = page.getByRole('dialog')
    await expect(dialog.getByRole('button', { name: /close/i })).toBeVisible()
    await expect
      .poll(async () => {
        const box = (await dialog.boundingBox())!
        const width = (await page.locator('header').boundingBox())!.width
        return [Math.round(box.x), Math.round(box.y), width - box.x - box.width]
      })
      .toEqual([12, 12, 12])
  })

  test('search results are a title, a path and a snippet', async ({ page }) => {
    await page.getByRole('button', { name: /search/i }).click()
    await page.getByRole('dialog').getByRole('combobox').fill('theme')
    const options = page.getByRole('dialog').getByRole('option')
    await expect(options.first()).toBeVisible()
    await expect(options.locator('pre, table, code')).toHaveCount(0)
    for (const option of (await options.all()).slice(0, 6))
      expect((await option.boundingBox())!.height).toBeLessThanOrEqual(130)
    await expect(
      options.filter({ hasText: 'Guide / Themes' }).first(),
    ).toBeAttached()
    // The query is marked where it matched. A page's own row has no mark when
    // only its sections matched.
    await expect(options.locator('mark').first()).toHaveText(/theme/i)
  })

  // The snippet is the row's last block: up to two lines of its own line
  // height, so a clamp of three would show a taller block.
  test('a search result snippet shows up to two lines', async ({ page }) => {
    await page.getByRole('button', { name: /search/i }).click()
    await page.getByRole('dialog').getByRole('combobox').fill('theme')
    const options = page.getByRole('dialog').getByRole('option')
    await expect(options.first()).toBeVisible()
    const snippets = await options.evaluateAll((rows) =>
      rows.flatMap((row) => {
        const blocks = [...row.querySelectorAll('div')]
        const block = blocks.length >= 3 ? blocks.at(-1)! : null
        if (!block) return []
        const style = getComputedStyle(block)
        const lineHeight =
          parseFloat(style.lineHeight) || parseFloat(style.fontSize) * 1.2
        return [
          {
            lines: block.getBoundingClientRect().height / lineHeight,
            // more text than fits: the clamp is what stops it
            clipped: block.scrollHeight > block.clientHeight + 1,
          },
        ]
      }),
    )
    expect(snippets.length).toBeGreaterThan(0)
    for (const { lines } of snippets) expect(lines).toBeLessThanOrEqual(2.05)
    // so the test would see a third line if the clamp allowed it
    expect(snippets.some((s) => s.lines > 1.95 && s.clipped)).toBe(true)
  })

  test('the page title scales with the screen', async ({ page }) => {
    // 8vw: a long word in the title fits a phone's column.
    await expect(page.locator('article h1')).toHaveCSS('font-size', '31.2px')
  })

  test('the heading bar is a keycap, with rounded corners', async ({
    page,
  }) => {
    await expect(page.getByRole('button', { name: 'On this page' })).toHaveCSS(
      'border-top-left-radius',
      '4px',
    )
  })

  for (const [what, button] of [
    ['drawer', 'Open menu'],
    ['search dialog', /search/i],
  ] as const) {
    test(`the ${what}'s scrim darkens the page in dark mode too`, async ({
      page,
    }) => {
      await page.emulateMedia({ colorScheme: 'dark' })
      await expect(page.locator('html')).toHaveClass(/dark/)
      await page.getByRole('button', { name: button }).click()
      await expect(page.getByRole('dialog')).toBeVisible()
      // The brightest channel of whatever fills the screen behind the dialog,
      // painted on a canvas so any CSS colour format reads the same.
      const brightest = await page.evaluate(() => {
        const scrim = [...document.querySelectorAll('body *')].find((el) => {
          const style = getComputedStyle(el)
          const box = el.getBoundingClientRect()
          return (
            style.position === 'fixed' &&
            box.height >= innerHeight &&
            box.x === 0 &&
            box.width > innerWidth / 2 &&
            style.backgroundColor !== 'rgba(0, 0, 0, 0)'
          )
        })!
        const canvas = document.createElement('canvas').getContext('2d')!
        canvas.fillStyle = getComputedStyle(scrim).backgroundColor
        canvas.fillRect(0, 0, 1, 1)
        const [r, g, b] = canvas.getImageData(0, 0, 1, 1).data
        return Math.max(r, g, b)
      })
      expect(brightest).toBeLessThan(40)
    })
  }

  test('the heading list has no gaps between its rows', async ({ page }) => {
    await page.getByRole('button', { name: 'On this page' }).click()
    const rows = page.locator('article li a[href^="#"]')
    const first = (await rows.nth(0).boundingBox())!
    const second = (await rows.nth(1).boundingBox())!
    expect(second.y).toBe(first.y + first.height)
    expect(first.x).toBe(16)
  })

  test('the heading list rows are larger in the dropdown than docked', async ({
    page,
  }) => {
    await page.getByRole('button', { name: 'On this page' }).click()
    await expect(page.locator('article li a[href^="#"]').first()).toHaveCSS(
      'font-size',
      '16px',
    )
  })

  const drawerKeyboard = (page: Page) => {
    const menu = page.getByRole('banner').getByRole('button', {
      name: 'Open menu',
    })
    const drawer = page.getByRole('dialog')
    return {
      menu,
      drawer,
      focusInDrawer: () =>
        drawer.evaluate((el) => el.contains(document.activeElement)),
    }
  }

  test('opening the drawer moves focus into it, and Escape returns it to the menu button', async ({
    page,
  }) => {
    const { menu, drawer, focusInDrawer } = drawerKeyboard(page)
    await menu.click()
    await expect(drawer).toBeVisible()
    await expect.poll(focusInDrawer).toBe(true)

    await page.keyboard.press('Escape')
    await expect(drawer).toBeHidden()
    await expect(menu).toBeFocused()
  })

  test('Tab and Shift+Tab never leave the open drawer', async ({ page }) => {
    const { menu, drawer, focusInDrawer } = drawerKeyboard(page)
    await menu.click()
    await expect(drawer).toBeVisible()
    await expect.poll(focusInDrawer).toBe(true)

    // more presses than the drawer has focusable elements, each way round
    for (const key of ['Tab', 'Shift+Tab'])
      for (let i = 0; i < 40; i++) {
        await page.keyboard.press(key)
        // Base UI parks focus on a guard span outside the dialog at either end
        // of the tab order and moves it back on the next animation frame, so
        // wait for focus to settle inside; a drawer that leaks stays outside.
        await expect
          .poll(focusInDrawer, { message: `${key} #${i + 1}` })
          .toBe(true)
      }
  })

  test('the drawer has a contents title, site links and both themes', async ({
    page,
  }) => {
    await page.getByRole('button', { name: 'Open menu' }).click()
    const drawer = page.getByRole('dialog')
    await expect(drawer.getByText('contents', { exact: true })).toBeVisible()
    await expect(drawer.getByText('Site', { exact: true })).toBeVisible()
    await expect(drawer.getByRole('link', { name: 'Home' })).toBeVisible()
    await drawer.getByRole('button', { name: 'Dark mode' }).click()
    await expect(page.locator('html')).toHaveClass(/dark/)
    await drawer.getByRole('button', { name: 'Light mode' }).click()
    await expect(page.locator('html')).toHaveClass(/light/)
  })

  test('"on this page" sticks directly under the header once scrolled past the title', async ({
    page,
  }) => {
    const header = page.getByRole('banner')
    const bar = headingBar(page)
    await expect(bar).toBeVisible()

    await page.evaluate(() => window.scrollTo(0, 1500))
    await page.waitForTimeout(250)

    // While stuck, the header drops to a 1px bottom line: 57px tall, and the
    // bar meets it exactly.
    const headerBox = (await header.boundingBox())!
    const barBox = (await bar.boundingBox())!
    expect(headerBox.y).toBe(0)
    expect(headerBox.height).toBe(57)
    expect(barBox.y).toBe(57)
  })

  test('scrolling in small steps turns the heading bar into a full-width strip', async ({
    page,
  }) => {
    await page.goto(THEMES)
    await hydrated(page)
    const start = (await headingBar(page).boundingBox())!.y
    await wheelDown(page, 10, async () => (await scrollY(page)) > start + 100)

    const width = await screenWidth(page)
    await expect.poll(() => barPlace(page)).toEqual([0, 57, width])
  })

  test('the stuck heading bar is named after the heading being read', async ({
    page,
  }) => {
    await page.goto(THEMES)
    await hydrated(page)
    // One jump, so this does not depend on how the bar notices small steps.
    await page.locator(`[id="${LATER.id}"]`).evaluate((el) => {
      el.scrollIntoView()
    })
    const bar = headingBar(page)
    await expect(bar).toHaveText(LATER.text, { useInnerText: true })
    await expect(bar).toHaveAccessibleName(LATER.text)
  })

  test('the open heading list is the one its button controls', async ({
    page,
  }) => {
    await page.goto(THEMES)
    await hydrated(page)
    const bar = headingBar(page)
    await bar.click()
    await expect(headingRows(page).first()).toBeVisible()

    await expect(bar).toHaveAttribute('aria-controls', /\S/)
    const id = await bar.getAttribute('aria-controls')
    const list = page.locator(`[id="${id}"]`)
    await expect(list).toBeVisible()
    await expect(list.locator('a[href^="#"]')).toHaveCount(
      await headingRows(page).count(),
    )
    await expect(list.locator('button')).toHaveCount(0)
  })

  test('Escape in the heading list closes it and returns focus to the bar', async ({
    page,
  }) => {
    await page.goto(THEMES)
    await hydrated(page)
    const bar = headingBar(page)
    await bar.focus()
    await page.keyboard.press('Enter')
    await expect(headingRows(page).first()).toBeVisible()
    await page.keyboard.press('Tab')
    await expect(headingRows(page).first()).toBeFocused()

    await page.keyboard.press('Escape')
    await expect(bar).toHaveAttribute('aria-expanded', 'false')
    await expect(headingRows(page).first()).toBeHidden()
    await expect(bar).toBeFocused()
  })

  test('tabbing past the last heading link closes the list', async ({
    page,
  }) => {
    await page.goto(THEMES)
    await hydrated(page)
    const bar = headingBar(page)
    await bar.focus()
    await page.keyboard.press('Enter')
    const rows = headingRows(page)
    await expect(rows.first()).toBeVisible()
    for (let i = await rows.count(); i > 0; i--)
      await page.keyboard.press('Tab')
    await expect(rows.last()).toBeFocused()
    await expect(bar).toHaveAttribute('aria-expanded', 'true')

    await page.keyboard.press('Tab')
    await expect(bar).toHaveAttribute('aria-expanded', 'false')
    await expect(rows.first()).toBeHidden()
  })

  test('a link in the heading list closes it and scrolls to the heading', async ({
    page,
  }) => {
    await page.goto(THEMES)
    await hydrated(page)
    const bar = headingBar(page)
    await bar.click()
    await headingRows(page).filter({ hasText: LATER.text }).click()

    await expect(bar).toHaveAttribute('aria-expanded', 'false')
    await expect(headingRows(page).first()).toBeHidden()
    // Below the header and the stuck strip (99px), near the top.
    await expect
      .poll(async () => {
        const top = await topOf(page, LATER.id)
        return top >= 99 && top < 200
      })
      .toBe(true)
  })

  test("the drawer's contents list scrolls to its last link", async ({
    page,
  }) => {
    await page.getByRole('button', { name: 'Open menu' }).click()
    const docs = page
      .getByRole('dialog')
      .getByRole('navigation', { name: 'Docs' })
    const last = docs.getByRole('link').last()
    // Otherwise the list fits and there is nothing to scroll.
    await expect(last).not.toBeInViewport()

    // Over the list, in the lower half of the drawer.
    await page.mouse.move(250, 600)
    for (let i = 0; i < 30; i++) {
      await page.mouse.wheel(0, 100)
      await page.waitForTimeout(30)
    }
    await expect(last).toBeInViewport({ ratio: 1 })
  })

  test('browser Back closes the drawer', async ({ page }) => {
    await page.goto(THEMES)
    await hydrated(page)
    // Survives only if the page is never loaded afresh.
    await page.evaluate(() => {
      document.body.dataset.sameDocument = 'yes'
    })
    const menu = page.getByRole('button', { name: 'Open menu' })
    const drawer = page.getByRole('dialog')
    await menu.click()
    await drawer.getByRole('link', { name: 'The layout file' }).click()
    await expect(page).toHaveURL(/\/docs\/layout-file\/$/)
    await expect(drawer).toBeHidden()
    await menu.click()
    await expect(drawer).toBeVisible()

    await page.goBack()
    await expect(page).toHaveURL(/\/docs\/themes\/$/)
    await expect(page.locator('body')).toHaveAttribute(
      'data-same-document',
      'yes',
    )
    await expect(drawer).toBeHidden()
  })
})

test('a heading bar scrolled past at a wide size is stuck after narrowing the window', async ({
  page,
}) => {
  await page.setViewportSize({ width: 1024, height: 768 })
  await page.goto(THEMES)
  await hydrated(page)
  await wheelDown(page, 100, async () => (await scrollY(page)) >= 1500)

  await page.setViewportSize({ width: 700, height: 844 })
  // The strip spans the article; how wide the article is at this size is
  // covered with the frameless article's tests.
  await expect
    .poll(async () => {
      const article = (await page.getByRole('article').boundingBox())!
      const [x, y, width] = await barPlace(page)
      return [x - Math.round(article.x), y, width - Math.round(article.width)]
    })
    .toEqual([0, 57, 0])
})

test('widening the window past the breakpoint closes the open drawer', async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(PAGE)
  await hydrated(page)
  await page.getByRole('button', { name: 'Open menu' }).click()
  await expect(page.getByRole('dialog')).toBeVisible()

  await page.setViewportSize({ width: 1024, height: 844 })

  // Role locators only match what is in the accessibility tree, which an open
  // modal removes the page from.
  await expect(page.getByRole('banner')).toBeVisible()
  await expect(page.getByRole('article')).toBeVisible()
  await wheelDown(page, 100, async () => (await scrollY(page)) > 0)

  // Closed, not merely out of sight at this width.
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(page.getByRole('dialog')).toBeHidden()
})

test("at 320px the drawer's theme buttons are on the screen", async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 640 })
  await page.goto(PAGE)
  await hydrated(page)
  await page.getByRole('button', { name: 'Open menu' }).click()
  const drawer = page.getByRole('dialog')
  await expect(drawer).toBeVisible()

  const themes = drawer.getByRole('button', { name: /\b(light|dark) mode\b/i })
  await expect(themes.first()).toBeVisible()
  const frame = (await drawer.boundingBox())!
  for (const button of await themes.all()) {
    const name = (await button.getAttribute('aria-label'))!
    await expect(button, name).toBeInViewport({ ratio: 1 })
    const box = (await button.boundingBox())!
    expect(box.x, name).toBeGreaterThanOrEqual(frame.x)
    expect(box.x + box.width, name).toBeLessThanOrEqual(frame.x + frame.width)
  }
})

// A tablet held upright, or a narrow window: still the phone arrangement, so
// the article has no frame.
for (const width of [700, 767]) {
  test(`at ${width}px the article is frameless and spans the screen`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 844 })
    await page.goto(PAGE)
    await hydrated(page)
    const main = page.getByRole('main')
    const frame = await main.evaluate((el) => {
      const s = getComputedStyle(el)
      return {
        border: [
          s.borderTopWidth,
          s.borderRightWidth,
          s.borderBottomWidth,
          s.borderLeftWidth,
        ].join(' '),
        outline: s.outlineStyle === 'none' ? '0px' : s.outlineWidth,
      }
    })
    expect(frame).toEqual({ border: '0px 0px 0px 0px', outline: '0px' })
    await expect(main.locator(':scope > .bar')).toBeHidden()
    const box = (await main.boundingBox())!
    expect([box.x, box.width]).toEqual([0, await screenWidth(page)])
  })
}

test.describe('700px', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 700, height: 844 })
    await page.goto(THEMES)
    await hydrated(page)
  })

  test('the article has 16px side padding', async ({ page }) => {
    const article = page.getByRole('article')
    await expect(article).toHaveCSS('padding-left', '16px')
    await expect(article).toHaveCSS('padding-right', '16px')
  })

  test('the heading keycap lines up with the text, 16px in', async ({
    page,
  }) => {
    expect((await headingBar(page).boundingBox())!.x).toBe(16)
  })

  test('the header logo lines up with the article text', async ({ page }) => {
    const logo = page
      .getByRole('banner')
      .getByRole('link', { name: 'tauler, home' })
    expect((await logo.boundingBox())!.x).toBe(16)
  })

  test('the stuck heading strip is as wide as the screen', async ({ page }) => {
    await page.evaluate(() => window.scrollTo(0, 1500))
    const width = await screenWidth(page)
    await expect.poll(() => barPlace(page)).toEqual([0, 57, width])
  })
})

test.describe('844x390', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 844, height: 390 })
  })

  test("the docked contents show the current page's link", async ({ page }) => {
    // One of the last pages in the contents.
    await page.goto('/docs/develop/taulerbox/')
    await hydrated(page)
    const list = page
      .getByRole('complementary', { name: 'Contents' })
      .getByRole('navigation', { name: 'Docs' })
    const current = list.locator('a[aria-current="page"]')
    await expect(current).toHaveCount(1)

    // Clipping by the list's own scroll box counts as out of the viewport.
    await expect(current).toBeInViewport({ ratio: 1 })
    const listBox = (await list.boundingBox())!
    const linkBox = (await current.boundingBox())!
    expect(linkBox.y).toBeGreaterThanOrEqual(listBox.y)
    expect(linkBox.y + linkBox.height).toBeLessThanOrEqual(
      listBox.y + listBox.height,
    )
  })

  test('the search dialog fits on the screen', async ({ page }) => {
    await page.goto(THEMES)
    await hydrated(page)
    const dialog = await openSearch(page)
    await dialog.getByRole('combobox').fill('theme')
    await expect(dialog.getByRole('option').first()).toBeVisible()
    // The dialog grows to its results.
    await page.waitForTimeout(500)

    const box = (await dialog.boundingBox())!
    expect(box.x).toBeGreaterThanOrEqual(0)
    expect(box.y).toBeGreaterThanOrEqual(0)
    expect(box.x + box.width).toBeLessThanOrEqual(844)
    expect(box.y + box.height).toBeLessThanOrEqual(390)
  })

  test('the search result selected from the keyboard stays on the screen', async ({
    page,
  }) => {
    await page.goto(THEMES)
    await hydrated(page)
    const dialog = await openSearch(page)
    await dialog.getByRole('combobox').fill('theme')
    const options = dialog.getByRole('option')
    await expect(options.nth(8)).toBeAttached()
    await page.waitForTimeout(500)
    for (let i = 0; i < 8; i++) {
      await page.keyboard.press('ArrowDown')
      await page.waitForTimeout(50)
    }

    const selected = dialog.locator('[role="option"][aria-selected="true"]')
    await expect(selected).toHaveCount(1)
    await expect(options.first()).toHaveAttribute('aria-selected', 'false')
    // Not scrolled out of the list (a sliver under the list's edge is fine),
    // and on the screen.
    await expect(selected).toBeInViewport({ ratio: 0.9 })
    const box = (await selected.boundingBox())!
    expect(box.y).toBeGreaterThanOrEqual(0)
    expect(box.y + box.height).toBeLessThanOrEqual(390)
  })
})

test.describe('768px', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize({ width: 768, height: 1024 })
    await page.goto(PAGE)
    await hydrated(page)
  })

  test('the contents are docked beside the article', async ({ page }) => {
    const contents = (await page
      .getByRole('complementary', { name: 'Contents' })
      .boundingBox())!
    // The article's tile (its title bar included), not the text inside it.
    const article = (await page.getByRole('main').boundingBox())!
    // Same row: tops within a few pixels of each other, contents to the left.
    expect(Math.abs(contents.y - article.y)).toBeLessThan(8)
    expect(contents.x + contents.width).toBeLessThanOrEqual(article.x + 1)
  })

  test('the "on this page" window gets a usable share of the column', async ({
    page,
  }) => {
    const window = (await page
      .getByRole('complementary', { name: 'On this page' })
      .boundingBox())!
    expect(window.height).toBeGreaterThan(180)
    expect(window.y + window.height).toBeLessThanOrEqual(1024)
  })

  test('the header offers "Star on GitHub" and gains an edge on scroll', async ({
    page,
  }) => {
    const header = page.getByRole('banner')
    await expect(
      header.getByRole('link', { name: 'Star on GitHub' }),
    ).toBeVisible()
    const edge = () =>
      page
        .locator('header')
        .evaluate((el) => getComputedStyle(el, '::after').height)
    expect(await edge()).not.toBe('4px')
    await page.evaluate(() => window.scrollTo(0, 600))
    await expect.poll(edge).toBe('4px')
  })

  test('the search dialog is 600px wide, 80px from the top', async ({
    page,
  }) => {
    await page.getByRole('button', { name: /search/i }).click()
    const dialog = page.getByRole('dialog')
    await expect
      .poll(async () => {
        const box = (await dialog.boundingBox())!
        return [Math.round(box.width), Math.round(box.y)]
      })
      .toEqual([600, 80])
  })

  test('there is no menu button', async ({ page }) => {
    await expect(page.getByRole('button', { name: 'Open menu' })).toBeHidden()
  })

  test('the article is a framed tile with a title bar', async ({ page }) => {
    const main = page.getByRole('main')
    await expect(main).toHaveCSS('border-top-width', '2px')
    await expect(main).toHaveCSS('border-left-width', '2px')
    await expect(main.locator(':scope > .bar')).toBeVisible()
  })

  test('the docked "on this page" list marks the heading being read', async ({
    page,
  }) => {
    await page.goto(THEMES)
    await hydrated(page)
    const docked = page.getByRole('complementary', { name: 'On this page' })
    const marked = page.locator('a[aria-current="location"]:visible')
    await expect(marked).toHaveCount(1)
    await expect(marked).toHaveText('Choosing a theme')

    // Until the later heading is just under the header.
    await wheelDown(page, 40, async () => (await topOf(page, LATER.id)) <= 110)
    await expect(marked).toHaveText(LATER.text)
    await expect(marked).toHaveCount(1)
    await expect(docked.locator('a[aria-current="location"]')).toHaveText(
      LATER.text,
    )
  })
})
