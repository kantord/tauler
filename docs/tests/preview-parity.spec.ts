import { test, expect, type Page } from '@playwright/test'

// What the preview accepts, refuses and warns about, against what the desktop does with
// the same layout file. Real wasm, real mouse events.

/**
 * Boot the runtime and leave `preview` on the page's `globalThis`: `log` for a test to
 * write to, and `mount(render)`, which draws a layout at the top of the viewport, above
 * the page itself, and returns the Mount. Returns the warnings the console gets from here
 * on.
 */
async function openPreview(page: Page) {
  await page.goto('/docs/component-reference/')
  await page.evaluate(async () => {
    // @ts-expect-error — /tauler/*.js is a build product tsc never sees
    const { boot, Mount } = await import('/tauler/runtime.js')
    await boot('/tauler/tauler_web_bg.wasm')
    const mount = (render: () => unknown) => {
      const el = document.createElement('div')
      el.id = 'preview'
      el.style.cssText =
        'position:fixed;top:0;left:0;width:400px;height:300px;z-index:99999'
      document.body.append(el)
      const mounted = new Mount(el, render)
      mounted.tick()
      return mounted
    }
    ;(globalThis as any).preview = { mount, log: [] }
  })
  const warnings: string[] = []
  page.on('console', (message) => {
    if (message.type() === 'warning') warnings.push(message.text())
  })
  return warnings
}

const logged = (page: Page) =>
  page.evaluate(() => (globalThis as any).preview.log)

test('a layout that warns, reads HOME and declares a Unit still draws', async ({
  page,
}) => {
  const warnings = await openPreview(page)
  await page.evaluate(() => {
    const { h, preview, unit, optativeSet, warn, HOME } = globalThis as any
    const Light = unit({
      key: (i: any) => i.id,
      value: (i: any) => i.on,
      reconciler: optativeSet({
        observe: () => {
          preview.log.push('observe')
          return []
        },
      }),
      enterOne: () => void preview.log.push('enter'),
    })
    preview.mount(() => {
      warn('low battery')
      return h(
        'root',
        null,
        h(Light, { id: 'desk', on: true }),
        h(
          'dom',
          null,
          h('p', null, typeof HOME),
          h(Light, { id: 'shelf', on: true }),
          h('p', null, 'after'),
        ),
      )
    })
  })

  const drawn = page.locator('#preview')
  await expect(drawn.locator('p')).toHaveText(['string', 'after'])
  await expect(drawn.locator('> *')).toHaveCount(2)
  expect(warnings.join('\n')).toContain('low battery')
  expect(await logged(page)).toEqual([])
})

// Each live control: what shows its value, and a drag that changes it, as fractions of
// the element that takes the drag. The knob is turned by its rim, from top to right.
const controls = [
  {
    name: 'knob',
    shows: '[style*="rotate"]',
    from: [0.5, 0.05],
    to: [0.95, 0.5],
  },
  {
    name: 'scrollarea',
    shows: '[style*="translate"]',
    from: [0.5, 0.5],
    to: [0.5, 0.2],
  },
  {
    name: 'scrollbar',
    shows: '[data-tauler-on~="drag"]',
    from: [0.5, 0.5],
    to: [0.5, 1.5],
  },
]

for (const { name, shows, from, to } of controls)
  test(`the live ${name} example can be dragged`, async ({ page }) => {
    await page.goto('/docs/component-reference/')
    const mount = page.locator(`.tauler-mount[data-tauler-example="${name}"]`)
    await expect(mount.locator('*').first()).toBeAttached()
    const handle = mount.locator('[data-tauler-on~="drag"]').first()
    await expect(handle, 'the example takes no drag').toBeVisible()
    await handle.scrollIntoViewIfNeeded()

    // Its own offset in the mount, so that scrolling the page is not a change.
    const shown = () =>
      mount.evaluate((el, selector) => {
        const node = el.querySelector(selector)!
        const top = node.getBoundingClientRect().top
        return [
          node.getAttribute('style'),
          Math.round(top - el.getBoundingClientRect().top),
        ]
      }, shows)
    const before = await shown()
    const box = (await handle.boundingBox())!
    const at = ([x, y]: number[]) =>
      [box.x + box.width * x, box.y + box.height * y] as const

    await page.mouse.move(...at(from))
    await page.mouse.down()
    await page.mouse.move(...at(to), { steps: 4 })
    await expect.poll(shown).not.toEqual(before)
    const during = await shown()
    await page.mouse.up()
    await page.mouse.move(0, 0)
    expect(await shown()).toEqual(during)
  })

test('a pointer cannot click an inline element, as on the desktop', async ({
  page,
}) => {
  const warnings = await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    const on = (name: string) => () => void preview.log.push(name)
    const line = { height: 40, margin: 0 }
    preview.mount(() =>
      h(
        'dom',
        null,
        h(
          'p',
          { style: line },
          h('span', { id: 'alone', on_click: on('alone') }, 'click me'),
        ),
        h(
          'p',
          { style: line, on_click: on('block') },
          h('span', { id: 'nested', on_click: on('nested') }, 'click me'),
        ),
        h(
          'div',
          { style: { height: 40, display: 'flex' } },
          h('span', { id: 'item', on_click: on('item') }, 'click me'),
        ),
        h(
          'p',
          { style: line },
          h(
            'span',
            { id: 'button', role: 'button', on_click: on('button') },
            'x',
          ),
        ),
      ),
    )
  })

  const press = async (id: string) => {
    const box = (await page.locator(`#preview #${id}`).boundingBox())!
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
  }
  await press('alone')
  await press('alone')
  await press('nested')
  await press('item')
  // A screen reader reaches the element without the pointer.
  await page
    .locator('#preview #button')
    .evaluate((el) => (el as HTMLElement).click())

  expect(await logged(page)).toEqual(['block', 'item', 'button'])
  expect(warnings.filter((w) => w.includes('alone'))).toHaveLength(1)
  expect(warnings.filter((w) => w.includes('id="item"'))).toHaveLength(0)
})

test('a style value that is not valid is named in the console once', async ({
  page,
}) => {
  const warnings = await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    const mounted = preview.mount(() =>
      h(
        'dom',
        null,
        h('p', { style: { width: '12 px' } }, 'drawn'),
        h('p', { style: { notAProperty: 'x' } }),
        h('p', {
          style: {
            translate: '0px -30px',
            rotate: '45deg',
            width: 12,
            opacity: 0.5,
            flexGrow: 1,
          },
        }),
      ),
    )
    mounted.tick()
  })

  await expect(page.locator('#preview p').first()).toHaveText('drawn')
  await expect.poll(() => warnings.length).toBeGreaterThan(0)
  expect(warnings).toHaveLength(1)
  expect(warnings[0]).toContain('width')
  expect(warnings[0]).toContain('12 px')
})
