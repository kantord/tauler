// The browser half of tauler.
//
// Everything here is glue. The components, the theme layer, the flattening step, the walk
// that produces markup and the globals a layout file is evaluated against all come from
// wasm — this file assigns them into the page's realm and drives the tick.
//
// The exceptions are `estoH` and the Stores, and both are deliberate: see the comment
// above `estoH`, and `state.js`.

import init, * as wasm from './tauler_web.js'
import { ESTO_FRAGMENT, ESTO_KIND } from './constants.js'
import { installStateHost, stateClock, withState } from './state.js'

/**
 * `h`'s dispatch, in JavaScript — a twin of `optative_script::runtime::h_fn`, and the only
 * one in the project (ADR 0027). It cannot come to wasm: its first case calls a JavaScript
 * component function.
 *
 * The geometry gate keeps it honest: diverge from `h_fn` and the box tree differs from
 * takumi's, so CI names the node.
 *
 * Three cases, in the Rust's order: a function tag is called immediately; the Fragment
 * singleton returns its children bare; anything else becomes inert `{type, props, children}`.
 * A fourth is the page's own: an Item is dropped here, because nothing collects Units.
 */
function estoH(type, props, ...children) {
  const kids = []
  flattenChildren(children, kids)

  if (typeof type === 'function') {
    return type({ ...(props ?? {}), children: kids })
  }
  if (type && typeof type === 'object' && ESTO_FRAGMENT in type) {
    return kids
  }
  if (type?.[ESTO_KIND]) return null
  // Nested rather than spread, so a caller's `type` or `children` cannot collide with this
  // wrapper's own. `taulerFlattenNode` un-nests them and applies the collision rule.
  const out = { ...(props ?? {}) }
  delete out.children
  return { type, props: out, children: kids }
}

/** Drops `null`, `undefined` and `false`; splices arrays in place. `true` survives. */
function flattenChildren(values, out) {
  for (const val of values) {
    if (val === null || val === undefined || val === false) continue
    if (Array.isArray(val)) flattenChildren(val, out)
    else out.push(val)
  }
}

/** Where a page's errors are kept: in a listener they otherwise disappear into the console. */
function reportError(where, error) {
  const message = `${where}: ${(error && error.stack) || error}`
  ;(globalThis.__taulerErrors ??= []).push(message)
  console.error('tauler:', message)
}

/** The `buttons` bit of a DOM `button`: 0 primary, 1 auxiliary, 2 secondary. */
const BUTTON_BITS = [1, 4, 2]

/** Warnings given already: each is about the layout file, which the next tick runs again. */
const warned = new Set()
function warnOnce(message) {
  if (warned.has(message)) return
  warned.add(message)
  console.warn('tauler:', message)
}

/**
 * Whether a pointer can reach `el`'s handler. On a desktop an inline element has no box of
 * its own, unless it is an image.
 */
function takesPointer(el) {
  if (el.localName === 'img' || getComputedStyle(el).display !== 'inline') return true
  const attrs = ['id', 'class']
    .filter((name) => el.hasAttribute(name))
    .map((name) => ` ${name}="${el.getAttribute(name)}"`)
  warnOnce(
    `inline elements cannot take clicks; move the handler to a block-level element: <${el.localName}${attrs.join('')}>`,
  )
  return false
}

/**
 * Name each `style` value the browser drops. A desktop refuses the whole layout; here it is
 * only a warning, because the browser's CSS parser is not takumi's. A property the browser
 * does not know is passed over, as on a desktop.
 */
function checkStyles(styles) {
  for (const [property, value] of styles) {
    if (property in document.documentElement.style && !CSS.supports(property, value))
      warnOnce(`invalid style: not a valid value — property: "${property}", value: "${value}"`)
  }
}

/** Every Mount that has ticked: what `wake` redraws. */
const live = new Set()
let waking = false

/**
 * Redraw every Mount, because a Stream or a Store any of them may read has changed.
 * In a microtask, so that several changes made together cost one tick. A Mount whose
 * element has left the page is forgotten.
 */
function wake() {
  if (waking) return
  waking = true
  queueMicrotask(() => {
    waking = false
    for (const mount of live) {
      if (!mount.connected) {
        live.delete(mount)
        continue
      }
      try {
        mount.tick()
      } catch (error) {
        reportError('tick', error)
      }
    }
  })
}

let booted = null

/** How many Mounts this page has made: each one's number is in its local Stores' identities. */
let mounts = 0

/**
 * Each D3Figure's latest registration, by key. A page runs `draw` itself, so this is where a
 * tick finds the function for a placeholder that has no drawing yet.
 *
 * Not cleared per tick: an element can be built before the tick that shows it — at a layout
 * file's module scope, once — so its registration must outlive that tick. Instead each tick
 * drops the keys its Mount no longer shows (`#placePictures`), which bounds this by the
 * figures on screen.
 *
 * Module scope rather than per Mount because the global `registerFigure` cannot tell which
 * Mount is evaluating. A Mount places its figures in the tick that evaluated them, so another
 * Mount's later pruning only costs a figure that leaves the screen, falls out of the cache
 * and comes back without being built again.
 */
const figures = new Map()

/** How many drawings of keys no longer on screen each Mount keeps. A key is a figure's whole
 * identity, so an evicted one is only drawn again — the bound is memory, not correctness.
 * Keys on screen are never evicted: they would be drawn again on the very next tick. */
const PICTURE_CACHE_SIZE = 64

let d3Loaded = null

let measureContext = null

/**
 * Whether the canvas took `font`. A canvas ignores a `font` it cannot parse and keeps
 * the previous one, so `font` is set over two different valid fonts: only a font it
 * refused leaves both in place, since no font serializes as both.
 */
function canvasTakes(font, prefix) {
  return ['serif', 'sans-serif'].some((sentinel) => {
    measureContext.font = prefix + sentinel
    const before = measureContext.font
    measureContext.font = font
    return measureContext.font !== before
  })
}

/**
 * `measureText`'s engine half in a page (the checks and the rounding are the shared
 * globals'): `[width, ascent, descent]` from a canvas, so the page measures with the
 * browser's font for `family`, not the desktop's (ADR 0028). `null` when the canvas
 * cannot parse `family` at all, as the desktop answers for a family takumi cannot
 * parse; the shared globals throw for it.
 */
function measureTextInCanvas(text, family, size, weight, style) {
  measureContext ??= document.createElement('canvas').getContext('2d')
  const prefix = `${style} ${weight} ${size}px `
  if (!canvasTakes(prefix + family, prefix)) return null
  const metrics = measureContext.measureText(text)
  return [metrics.width, metrics.fontBoundingBoxAscent, metrics.fontBoundingBoxDescent]
}

/**
 * d3, loaded on the first figure and never again. A page with no D3Figure never downloads
 * it — the same rule the desktop's draw runtime follows. The bundle is a UMD script that
 * sets `globalThis.d3`; importing it as a module runs it for that side effect.
 */
function loadD3() {
  d3Loaded ??= import('/tauler/d3.min.js').then(() => globalThis.d3)
  return d3Loaded
}

/**
 * Load the wasm module and install everything a layout file expects on `globalThis`.
 *
 * Idempotent: every mount on a page shares one module and one realm, which is also what
 * lets `setStreamValue` reach them all at once.
 */
export function boot(wasmUrl) {
  if (booted) return booted
  booted = (async () => {
    await init({ module_or_path: wasmUrl })

    // Every `__ui_*` export is a component, named as the ES module and QuickJS name it.
    for (const [name, value] of Object.entries(wasm)) {
      if (name.startsWith('__ui_')) globalThis[name] = value
    }

    globalThis.useStringStream = wasm.taulerUseStringStream
    globalThis.registerModule = (bin, props) => wasm.taulerRegisterModule(bin, props)
    globalThis.registerFigure = (key, width, height, draw) =>
      figures.set(key, { width, height, draw })
    globalThis.__tauler_theme_color = wasm.taulerThemeColor
    // Synchronous, unlike `crypto.subtle`: the shared `D3Figure` global hashes an
    // object key mid-render to name its Picture, as QuickJS does on the desktop.
    globalThis.__tauler_sha256 = wasm.taulerSha256
    globalThis.__tauler_measure_text = measureTextInCanvas
    globalThis.__esto_h = estoH
    globalThis.Fragment = { [ESTO_FRAGMENT]: true }
    globalThis.warn = (message) => console.warn('tauler:', message)
    globalThis.HOME = ''
    // A Unit can be declared and is never run: a page has no reconciler for layout files.
    globalThis.unit = (def) => (def.desired === undefined ? { [ESTO_KIND]: true, ...def } : def)
    globalThis.optativeSet = globalThis.optativeJsonSet = (opts) => ({ ...opts })
    // Behind `store`, which a layout file imports from "tauler" (`state.js`).
    installStateHost()

    // The shared source, byte for byte what QuickJS is given.
    ;(0, eval)(wasm.taulerGlobalsJs())

    // Assembled as `jsx.rs` assembles it, against the same `__tauler_flatten_node` the
    // shared globals just defined: each node must be flat by the time a Rust component
    // consumes it as `children`.
    // The assembly itself is the shared globals' (`__tauler_h` in
    // `tauler-core/src/local_store.rs`), which also keeps the component now running on
    // the stack a local Store is named from; only the factory differs per engine.
    globalThis.h = globalThis.__tauler_h(estoH)

    // Last: each shim calls a `__ui_*` global that has to exist already.
    ;(0, eval)(wasm.taulerBootstrapJs())
  })()
  return booted
}

/** One layout, in one Mount node: everything inside it is tauler's. */
export class Mount {
  #element
  #render
  #theme
  /** Finished `<svg>` markup by figure key, least recently used first. Per Mount: two
   * layouts on one page may well use the same key for different figures. */
  #pictures = new Map()
  /** The figure keys the latest tick placed: never evicted from `#pictures`. */
  #onScreen = new Set()
  /** Keys whose drawing is waiting on d3, so ticks in the meantime do not draw them again. */
  #drawing = new Set()
  /** Keys whose `draw` threw. Not retried: a tick can come many times a second, and the
   * desktop gives a failing key one warning too (`src/d3_figure/draw.rs`). A new key — the
   * author's fix, or new data — is a new figure and gets drawn. */
  #failed = new Set()

  /** The latest tick's markup, its elements' handlers by path, and its handler functions. */
  #markup = null
  #bindings = new Map()
  #handlers = []
  /** The drag in progress, measured against its press (ADR 0020). */
  #drag = null
  /** Whether a handler took the latest press. */
  #taken = false

  /** This Mount's render as the shared globals wrap it; made on the first tick, after boot. */
  #rendering = null
  /** The first link of every local Store's identity beneath this Mount. */
  #root = `mount:${++mounts}`

  constructor(element, render, theme = 'dark') {
    this.#element = element
    this.#render = render
    this.#theme = theme
    const listen = (type, listener) =>
      element.addEventListener(type, (event) => {
        try {
          listener(event)
        } catch (error) {
          reportError(type, error)
        }
      })
    listen('pointerdown', (e) => this.#press(e))
    listen('pointermove', (e) => this.#move(e))
    listen('pointerup', (e) => this.#release(e))
    listen('pointercancel', (e) => this.#release(e))
    listen('click', (e) => this.#activate(e))
    // A desktop panel has no text selection, autoscroll or menu, so a press that a
    // handler took must not start the browser's own.
    for (const type of ['mousedown', 'contextmenu'])
      listen(type, (e) => {
        if (this.#taken) e.preventDefault()
      })
  }

  get connected() {
    return this.#element.isConnected
  }

  /**
   * One tick: evaluate, resolve the theme, walk to markup, and replace the
   * subtree if the markup changed.
   *
   * Rebuilding rather than diffing is ADR 0007 unchanged, not a shortcut. It costs focus,
   * selection and CSS transitions — which a documentation preview does not have. A live
   * deployment swaps this line for a keyed diff and nothing else moves.
   */
  tick() {
    live.add(this)
    const { evaluated, handlers } = this.#evaluate()
    const tree = wasm.taulerResolveTheme(evaluated, this.#theme)
    const out = wasm.taulerRender(tree)
    if (out.kind !== 'dom') {
      throw new Error(`tauler: unknown render output kind ${JSON.stringify(out.kind)}`)
    }
    this.#handlers = handlers
    this.#bindings = new Map(out.handlers.map((b) => [b.path, b]))
    if (out.dom === this.#markup) return
    this.#markup = out.dom
    checkStyles(out.styles)
    this.#element.innerHTML = out.dom
    this.#placePictures()
  }

  /**
   * Swap each Picture placeholder (`data-tauler-picture`, see `dom.rs`) for its figure's
   * drawing: from the cache when this key was drawn before, otherwise once d3 has loaded.
   *
   * A key that does not change is never drawn twice — that is what `key` promises an author
   * — so a rebuild re-inserts the cached markup rather than running `draw` again.
   *
   * Then forgets the registrations of keys this Mount no longer shows (see `figures`).
   */
  #placePictures() {
    const onScreen = new Set()
    for (const el of this.#element.querySelectorAll('[data-tauler-picture]')) {
      const key = el.getAttribute('data-tauler-picture')
      onScreen.add(key)
      const markup = this.#pictures.get(key)
      if (markup !== undefined) {
        // Re-inserted as most recently used.
        this.#pictures.delete(key)
        this.#pictures.set(key, markup)
        el.outerHTML = markup
        continue
      }
      const figure = figures.get(key)
      if (figure && !this.#drawing.has(key) && !this.#failed.has(key)) this.#draw(key, figure)
    }
    this.#onScreen = onScreen
    for (const key of figures.keys()) if (!onScreen.has(key)) figures.delete(key)
    this.#evictOffScreen()
  }

  /** Drop the least recently used drawings beyond `PICTURE_CACHE_SIZE` of the keys not on
   * screen. */
  #evictOffScreen() {
    let excess = -PICTURE_CACHE_SIZE
    for (const key of this.#pictures.keys()) if (!this.#onScreen.has(key)) excess++
    for (const key of this.#pictures.keys()) {
      if (excess <= 0) break
      if (!this.#onScreen.has(key)) {
        this.#pictures.delete(key)
        excess--
      }
    }
  }

  /**
   * Run one figure's `draw` against a real `<svg>`, keep the markup, and fill the
   * placeholders. A failing `draw` leaves its placeholder empty, as a failed Picture does on
   * a desktop, and its key is not drawn again.
   */
  async #draw(key, { width, height, draw }) {
    this.#drawing.add(key)
    try {
      const d3 = await loadD3()
      const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
      svg.setAttribute('xmlns', 'http://www.w3.org/2000/svg')
      svg.setAttribute('width', String(width))
      svg.setAttribute('height', String(height))
      svg.setAttribute('viewBox', `0 0 ${width} ${height}`)
      // The same root attributes the desktop's draw runtime gives its svg (`jsx.rs`), so
      // one `draw` produces the same figure in both places.
      svg.setAttribute('font-family', 'sans-serif')
      // `key` is the Picture's resolved name, the same `{ name }` the desktop passes.
      draw(d3.select(svg), d3, { name: key })
      const markup = svg.outerHTML

      this.#pictures.set(key, markup)
      this.#evictOffScreen()
      // Looked up now, not when the draw was requested: every tick since replaced the
      // subtree, so the element that asked may be gone and others with the key may exist.
      const selector = `[data-tauler-picture="${CSS.escape(key)}"]`
      for (const el of this.#element.querySelectorAll(selector)) el.outerHTML = markup
    } catch (error) {
      console.warn(`tauler: <D3Figure key=${JSON.stringify(key)}> failed to draw:`, error)
      this.#failed.add(key)
      if (this.#failed.size > PICTURE_CACHE_SIZE) {
        this.#failed.delete(this.#failed.keys().next().value)
      }
    } finally {
      this.#drawing.delete(key)
    }
  }

  /**
   * Run the layout file with this Mount's theme as `ctx.theme`: the tree, and the handler
   * functions its `{$handler: n}` references name.
   *
   * Every Mount shares one realm, so `ctx` is set just before each evaluation rather than
   * once: evaluation is synchronous, so no other Mount can run in between.
   */
  #evaluate() {
    globalThis.ctx = { ...globalThis.ctx, theme: wasm.taulerThemeCtx(this.#theme) }
    // Every Mount runs in one realm, so two Mounts of one layout file build the same
    // local identities. `__tauler_rendering` (`tauler-core/src/local_store.rs`) gives
    // each its own first link and its own set of declarations, so they share no local
    // Store and neither drops the other's.
    this.#rendering ??= globalThis.__tauler_rendering(() => this.#render(), this.#root)
    // Handlers register in a copy of what module scope registered, which every tick
    // shares: ids stay right, and nothing piles up from one tick or Mount to the next.
    const shared = globalThis.__tauler_handlers
    const handlers = (globalThis.__tauler_handlers = [...shared])
    try {
      return { evaluated: withState(this.#rendering), handlers }
    } finally {
      globalThis.__tauler_handlers = shared
    }
  }

  /**
   * The topmost element under the pointer that carries a handler, as `hit_test.rs` finds
   * it: an element without one lets the press through. Not `event.target`, which is the
   * Mount itself while a drag holds the pointer.
   */
  #hit(event) {
    return document
      .elementsFromPoint(event.clientX, event.clientY)
      .find(
        (el) =>
          el.hasAttribute('data-tauler-on') && this.#element.contains(el) && takesPointer(el),
      )
  }

  #bindingOf(node) {
    return this.#bindings.get(node.getAttribute('data-tauler-path'))
  }

  /** `App::pointer_pressed`: `on_click`, then `on_drag`, whose first event is the press. */
  #press(event) {
    this.#drag = null
    const node = this.#hit(event)
    this.#taken = node !== undefined
    if (!node) return
    const { on_click, on_drag } = this.#bindingOf(node)
    const rect = node.getBoundingClientRect()
    const press = pointIn(rect, event)
    const pointer = pointerPayload(rect, press, press, event.buttons)

    if (on_click) {
      try {
        send(this.#call(this.#resolve(on_click), pointer))
      } catch (error) {
        reportError('on_click', error)
      }
    }
    if (!on_drag) return
    // Everything a drag needs is kept from the press, and the Mount holds the pointer,
    // because the pressed element is gone at the next redraw.
    const handler = this.#resolve(on_drag)
    this.#element.setPointerCapture(event.pointerId)
    this.#drag = { pointerId: event.pointerId, handler, rect, press, last: null, failed: false }
    const events = this.#call(handler, pointer)
    this.#drag.last = JSON.stringify(events)
    send(events)
  }

  #move(event) {
    // A second button does not fire `pointerdown` or `pointerup`: it is a move that
    // names a button.
    if (event.button !== -1) {
      if (event.buttons & BUTTON_BITS[event.button]) this.#press(event)
      else this.#release(event)
      return
    }
    const drag = this.#drag
    // Only the primary button drags, as on X11.
    if (drag?.pointerId !== event.pointerId || !(event.buttons & 1)) return
    const at = pointIn(drag.rect, event)
    let events
    try {
      events = this.#call(drag.handler, pointerPayload(drag.rect, at, drag.press, event.buttons))
    } catch (error) {
      if (!drag.failed) reportError('on_drag', error)
      drag.failed = true
      return
    }
    const json = JSON.stringify(events)
    if (events === null || json === drag.last) return
    drag.last = json
    send(events)
  }

  #release(event) {
    if (this.#drag?.pointerId === event.pointerId) this.#drag = null
  }

  /** A click no pointer made is a screen reader's: a press at the element's corner
   * (ADR 0038). */
  #activate(event) {
    if (event.detail !== 0) return
    const node = event.target
    if (!node.matches('[role="button"][data-tauler-on~="click"]')) return
    const corner = { x: 0, y: 0 }
    const pointer = pointerPayload(node.getBoundingClientRect(), corner, corner, 1)
    send(this.#call(this.#resolve(this.#bindingOf(node).on_click), pointer))
  }

  /** A handler is an array of intents or `{$handler: n}`, naming a function this Mount's
   * latest tick registered (ADR 0021). */
  #resolve(handler) {
    return Array.isArray(handler) ? handler : this.#handlers[handler.$handler]
  }

  /** The intents of a resolved handler, or null. Redraws only if it changed a Store. */
  #call(handler, pointer) {
    if (typeof handler !== 'function') return handler ?? null
    const before = stateClock()
    const intents = withState(() => globalThis.__tauler_intents(handler(pointer)))
    if (stateClock() !== before) wake()
    return intents
  }
}

/** Where `event` is, from the top-left of `rect`. */
function pointIn(rect, event) {
  return { x: event.clientX - rect.left, y: event.clientY - rect.top }
}

function pointerPayload(rect, at, press, buttons) {
  return {
    x: at.x,
    y: at.y,
    press_x: press.x,
    press_y: press.y,
    width: rect.width,
    height: rect.height,
    // The three buttons a desktop reports, without a mouse's back and forward.
    buttons: buttons & 7,
  }
}

/** The Transport of each channel. On a desktop it is a subprocess; in a page, whatever
 * registered the channel. */
const transports = new Map()

export function registerTransport(channel, handler) {
  transports.set(channel, handler)
}

/** Hand each intent to its Transport. One that fails never stops the others. */
function send(intents) {
  for (const intent of intents ?? []) {
    const transport = transports.get(intent?.channel)
    if (!transport) {
      console.warn('tauler: no Transport is registered for', intent?.channel)
      continue
    }
    try {
      transport(intent.event)
    } catch (error) {
      reportError(`Transport ${intent.channel}`, error)
    }
  }
}

/** Push a Stream value in, from anywhere. The Transport's write side. A value that differs
 * from the last one redraws every Mount. */
export function setStreamValue(bin, script, line) {
  if (wasm.taulerSetStreamValue(bin, script ?? undefined, String(line))) wake()
}
