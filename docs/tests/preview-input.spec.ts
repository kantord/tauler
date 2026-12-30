import { test, expect, type Page } from '@playwright/test'

// Pointer input and redraws in a page (tauler-web/js/runtime.js), against what the desktop
// does with the same layout: `App::on_pointer` in `src/app.rs` and ADRs 0018, 0020, 0021,
// 0022 and 0038. Real wasm, real mouse events.

/**
 * Boot the runtime and leave `preview` on the page's `globalThis`: the runtime's exports,
 * `log` for a test to write to, and `mount(render, left)`, which draws a layout at the top
 * of the viewport, above the page itself.
 */
async function openPreview(page: Page) {
  await page.goto('/docs/component-reference/')
  await page.evaluate(async () => {
    // @ts-expect-error — /tauler/*.js is a build product tsc never sees
    const runtime = await import('/tauler/runtime.js')
    await runtime.boot('/tauler/tauler_web_bg.wasm')
    const mount = (render: () => unknown, left = 0) => {
      const el = document.createElement('div')
      el.style.cssText = `position:fixed;top:0;left:${left}px;width:400px;height:300px;z-index:99999`
      document.body.append(el)
      new runtime.Mount(el, render).tick()
      return el
    }
    ;(globalThis as any).preview = { ...runtime, mount, log: [] }
  })
}

const logged = (page: Page) =>
  page.evaluate(() => (globalThis as any).preview.log)

test('a press reports which button is down', async ({ page }) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    const on_click = (p: any) => void preview.log.push(p.buttons)
    preview.mount(() =>
      h('dom', null, h('div', { style: { width: 100, height: 40 }, on_click })),
    )
  })

  for (const button of ['left', 'right', 'middle'] as const)
    await page.mouse.click(20, 20, { button })

  expect(await logged(page)).toEqual([1, 2, 4])
})

test('pressing a second button while the first is held is a press of its own', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    const on_click = (p: any) => void preview.log.push(p.buttons)
    preview.mount(() =>
      h('dom', null, h('div', { style: { width: 100, height: 40 }, on_click })),
    )
  })

  await page.mouse.move(20, 20)
  await page.mouse.down()
  await page.mouse.down({ button: 'right' })
  await page.mouse.up({ button: 'right' })
  await page.mouse.up()

  expect(await logged(page)).toEqual([1, 3])
})

test('a right click opens the browser menu only where no handler took it', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview, __tauler_store } = globalThis as any
    const popup = __tauler_store({ open: true }, 'menu-test#popup', 'page')
    const box = { width: 100, height: 40 }
    preview.mount(() =>
      h(
        'dom',
        null,
        h(
          'div',
          null,
          h('div', { style: box, on_click: () => [] }),
          h('div', { style: box }),
          popup.open &&
            h('div', { style: box, on_click: () => void (popup.open = false) }),
        ),
      ),
    )
    document.addEventListener('contextmenu', (e) =>
      preview.log.push(e.defaultPrevented),
    )
  })

  await page.mouse.click(20, 20, { button: 'right' }) // has a handler
  await page.mouse.click(20, 60, { button: 'right' }) // has none
  await page.mouse.click(20, 100, { button: 'right' }) // its handler removes it

  expect(await logged(page)).toEqual([true, false, true])
})

test('a drag stays with the element and the box it was pressed in', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview, __tauler_store } = globalThis as any
    const drag = __tauler_store({ x: 0 }, 'drag-test#drag', 'page')
    // Every move writes the store, and the redraw moves and widens the element.
    const on_drag = (p: any) => {
      drag.x = p.x
      preview.log.push([p.x, p.press_x, p.width])
    }
    preview.mount(() =>
      h(
        'dom',
        null,
        h('div', {
          style: { width: 100 + drag.x, height: 40, marginLeft: drag.x },
          on_drag,
        }),
      ),
    )
  })

  await page.mouse.move(20, 20)
  await page.mouse.down()
  await page.mouse.move(50, 20)
  await page.mouse.move(300, 200) // outside its box
  await page.mouse.move(10, 20)
  await page.mouse.up()
  await page.mouse.move(60, 20)

  expect(await logged(page)).toEqual([
    [20, 20, 100],
    [50, 20, 100],
    [300, 20, 100],
    [10, 20, 100],
  ])
})

test('a press runs on_click and then on_drag of the same element', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    preview.mount(() =>
      h(
        'dom',
        null,
        h('div', {
          style: { width: 100, height: 40 },
          on_drag: () => void preview.log.push('drag'),
          on_click: () => void preview.log.push('click'),
        }),
      ),
    )
  })

  await page.mouse.click(20, 20)

  expect(await logged(page)).toEqual(['click', 'drag'])
})

test('a drag sends the same events once', async ({ page }) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    preview.registerTransport('drag-test', (event: any) =>
      preview.log.push(event.step),
    )
    const on_drag = (p: any) => [
      { channel: 'drag-test', event: { step: Math.floor(p.x / 50) } },
    ]
    preview.mount(() =>
      h('dom', null, h('div', { style: { width: 200, height: 40 }, on_drag })),
    )
  })

  await page.mouse.move(10, 20)
  await page.mouse.down()
  for (const x of [20, 30, 60, 70, 20]) await page.mouse.move(x, 20)
  await page.mouse.up()

  expect(await logged(page)).toEqual([0, 1, 0])
})

test('a click finds its handler past siblings that draw nothing', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    const button = (name: string) =>
      h('div', {
        style: { width: 100, height: 40 },
        on_click: () => void preview.log.push(name),
      })
    preview.mount(() =>
      h(
        'dom',
        null,
        h('div', null, '', button('first'), true, button('second')),
        h('div', null, h('style', null, 'p {}'), button('third')),
      ),
    )
  })

  for (const y of [20, 60, 100]) await page.mouse.click(20, y)

  expect(await logged(page)).toEqual(['first', 'second', 'third'])
})

test('a click passes through an element that has no handler', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    const box = { width: 100, height: 40 }
    preview.mount(() =>
      h(
        'dom',
        null,
        h(
          'div',
          null,
          h('div', {
            style: box,
            on_click: () => void preview.log.push('under'),
          }),
          h('div', { style: { ...box, position: 'absolute', top: 0 } }),
        ),
      ),
    )
  })

  await page.mouse.click(20, 20)

  expect(await logged(page)).toEqual(['under'])
})

test('a click runs the layout again once, and only when it changed something', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview, __tauler_store } = globalThis as any
    const desk = __tauler_store({ clicks: 0 }, 'redraw-test#desk', 'page')
    const box = { width: 100, height: 40 }
    preview.mount(() => {
      preview.log.push(desk.clicks)
      return h(
        'dom',
        null,
        h('div', { style: box, on_click: () => void (desk.clicks += 1) }),
        h('div', { style: box, on_click: () => {} }),
      )
    })
  })

  await page.mouse.click(20, 60) // changes nothing
  await page.waitForTimeout(100)
  expect(await logged(page)).toEqual([0])

  await page.mouse.click(20, 20)
  await page.waitForTimeout(100)
  expect(await logged(page)).toEqual([0, 1])
})

test('a new Stream value redraws the layout that reads it', async ({
  page,
}) => {
  await openPreview(page)
  const text = await page.evaluate(async () => {
    const { h, preview, useStringStream } = globalThis as any
    const el = preview.mount(() =>
      h('dom', null, h('div', null, useStringStream('redraw-test'))),
    )
    preview.setStreamValue('redraw-test', null, 'fresh')
    await new Promise((resolve) => setTimeout(resolve, 100))
    return el.textContent
  })

  expect(text).toBe('fresh')
})

test('a Store written in one Mount redraws another that reads it', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview, __tauler_store } = globalThis as any
    const desk = __tauler_store({ clicks: 0 }, 'shared-test#desk', 'page')
    preview.mount(() =>
      h(
        'dom',
        null,
        h('div', {
          style: { width: 100, height: 40 },
          on_click: () => void (desk.clicks += 1),
        }),
      ),
    )
    preview.other = preview.mount(
      () => h('dom', null, h('div', null, `clicks: ${desk.clicks}`)),
      400,
    )
  })

  await page.mouse.click(20, 20)
  await page.waitForTimeout(100)

  expect(
    await page.evaluate(() => (globalThis as any).preview.other.textContent),
  ).toBe('clicks: 1')
})

test('activating a button without a pointer is a press at its corner', async ({
  page,
}) => {
  await openPreview(page)
  await page.evaluate(() => {
    const { h, preview } = globalThis as any
    const el = preview.mount(() =>
      h(
        'dom',
        null,
        h('div', {
          role: 'button',
          style: { width: 100, height: 40 },
          on_click: (p: any) => void preview.log.push(p),
        }),
      ),
    )
    // What a screen reader does: a click event with no press before it.
    el.querySelector('[role=button]').click()
  })

  expect(await logged(page)).toEqual([
    { x: 0, y: 0, press_x: 0, press_y: 0, width: 100, height: 40, buttons: 1 },
  ])
})
