//! Everything a layout file can reach, as source.
//!
//! One string, evaluated verbatim in whichever JavaScript realm is running the layout
//! file — QuickJS on a desktop, the browser's own engine in a page. That is what ADR 0027
//! means by two engines sharing source rather than sharing an implementation: `useDispatch`,
//! the handler registry, pointer capture and step rounding are written once here and are
//! the same characters in both.
//!
//! It lives in this crate rather than beside the QuickJS evaluator for exactly that
//! reason — the browser has no rquickjs to reach through.

pub const JSX_GLOBALS_JS: &str = concat!(
    r#"
    // `h`'s per-node reshape: the factory's `{type, props, children}` into the layout
    // tree's flat shape. In JavaScript rather than a Rust callback because it is pure data
    // movement and the boundary is not free — as a callback it converted every node to
    // `serde_json` and back once per element, measured at 60% of an entire evaluation.
    //
    // One level deep is enough: every child came from its own `h` call and is already
    // flat. `flatten::flatten_passthrough` stays as the whole-tree safety net for anything
    // that reached the tree another way.
    globalThis.__tauler_flatten_node = (v) => {
        if (v === null || typeof v !== 'object' || Array.isArray(v)) return v;
        if (!('type' in v) || !('props' in v)) return v;
        const out = { type: v.type };
        const p = v.props;
        if (p !== null && typeof p === 'object') for (const k in p) out[k] = p[k];
        out.children = 'children' in v ? v.children : [];
        return out;
    };
    // A theme colour as a value, at an optional alpha — the colour `bg-<token>/NN` paints.
    // The colour logic is Rust's (`theme::resolver::theme_color`), shared with the class path.
    globalThis.themeColor = (token, alpha) =>
        __tauler_theme_color(
            globalThis.ctx?.theme?.colors ?? {},
            String(token),
            alpha == null ? undefined : Number(alpha),
        );
    // How wide `text` is drawn on one line, spaces kept and each tab or line-break
    // character turned into a space as a canvas does, and how far the family's first
    // face reaches above and below the baseline, in px rounded to 1/64. The measuring
    // is the engine's own `__tauler_measure_text` (the bar's fonts on a desktop, the
    // browser's in a page); the checks and the rounding are here, so both engines
    // refuse and round alike. A family no font answers is not an error: the engine
    // measures the fallback it would draw with. A family that is not a CSS family
    // list at all is: the engine answers `null`, because only its own CSS parser
    // knows what it accepts, and the throw is here.
    globalThis.measureText = (text, options) => {
        if (typeof text !== "string") {
            throw new TypeError("measureText: text must be a string, got " + typeof text);
        }
        const { family, size, weight = 400, style = "normal" } = options ?? {};
        if (typeof family !== "string" || !family.split(",").some((name) => name.trim() !== "")) {
            throw new TypeError("measureText: family must name at least one font family, as CSS font-family does");
        }
        if (typeof size !== "number" || !Number.isFinite(size) || size <= 0) {
            throw new TypeError("measureText: size must be a finite number of pixels greater than 0");
        }
        if (typeof weight !== "number" || !(weight >= 1 && weight <= 1000)) {
            throw new TypeError("measureText: weight must be a number from 1 to 1000");
        }
        if (style !== "normal" && style !== "italic" && style !== "oblique") {
            throw new TypeError('measureText: style must be "normal", "italic" or "oblique"');
        }
        const line = text.replace(/[\t\n\f\r]/g, " ");
        const measured = __tauler_measure_text(line, family, size, weight, style);
        if (measured == null) {
            throw new TypeError("measureText: family " + JSON.stringify(family) + " is not a CSS font-family list");
        }
        const [width, ascent, descent] = measured;
        const px = (v) => Math.round(v * 64) / 64;
        return { width: px(width), ascent: px(ascent), descent: px(descent) };
    };
    globalThis.useJSONStream = (bin, script) => {
        const str = useStringStream(bin, script);
        if (!str) return null;
        try { return JSON.parse(str); } catch { return null; }
    };
    // A Dispatch handle for the subprocess `bin`: each property is a function that
    // builds the intent carrying one event to it.
    //
    // `props` are merged into the subprocess's init event (see merge_module_props in
    // app.rs), so they are load-bearing. Registering the same bin more than once
    // contributes every declaration's props (see registerModule): one subprocess, union
    // of props.
    globalThis.useDispatch = (bin, props) => {
        registerModule(bin, props ?? {});
        return new Proxy({}, {
            get: (_, type) => (args) => (__tauler_built = {
                channel: bin,
                event: { type: String(type), ...args }
            })
        });
    };
    // A Service: a subprocess the layout both reads and dispatches to. The pair is
    // `[state, dispatch]`, in the order of React's `useReducer`.
    globalThis.useService = (bin, props) => [useJSONStream(bin), useDispatch(bin, props)];
    // Deprecated: the name `useDispatch` had before a subprocess that is read and
    // dispatched to was called a Service. The same function, kept until the layout files
    // that say `useEvents` are migrated.
    globalThis.useEvents = globalThis.useDispatch;
    // Declaration only: <I3Layout> reads these, positions them, and emits the
    // real <panel> nodes. Kept a marker rather than a panel because a panel's
    // position depends on every sibling declared before it.
    globalThis.Panel = (props) => ({ ...props, __i3panel: true });
    // Dispatch only — the layout arithmetic is `ui::components::i3_layout`.
    // The gaps must be registered here rather than in Rust: registration is a
    // JS-side call, and a Rust component has no context to make one.
    //
    // <Workspaces> is handled separately from plain <Panel>s: its thickness isn't
    // declared, it's measured (see `src/workspaces.rs`, which needs takumi and so
    // can't live beside i3_layout.rs in this takumi-free crate — ADR 0010). The
    // render-prop was already called eagerly when `h()` evaluated <Workspaces>, so
    // by the time it is a child here it is just `{__workspaces: true, wrapperTree}`.
    // A misplaced or repeated <Workspaces> degrades rather than fails the whole bar
    // (same rule as an unknown <Panel> anchor): only the last declared one is used,
    // and anything after it is silently dropped along with it — but "silently" only
    // as far as the layout goes. There is no `console` in this runtime to warn from
    // here, so `misplaced` crosses into `__workspaces_layout` and is reported from
    // Rust (`src/jsx.rs`), where `tracing::warn!` actually reaches a log.
    globalThis.I3Layout = ({ module, children }) => {
        const all = (Array.isArray(children) ? children : [children]).filter(Boolean);
        const workspacesDecls = all.filter((d) => d.__workspaces);
        const lastWorkspaces = workspacesDecls[workspacesDecls.length - 1];
        const misplaced = !!lastWorkspaces
            && (workspacesDecls.length > 1 || all[all.length - 1] !== lastWorkspaces);
        const decls = all.filter((d) => !d.__workspaces);
        const out = __ui_i3_layout({
            children: decls,
            width: ctx.screen_width,
            height: ctx.screen_height,
        });
        let panels = out.panels;
        let gaps = out.gaps;
        if (lastWorkspaces) {
            const freeX = gaps.left;
            const freeY = gaps.top;
            // Declared gaps can exceed the screen (a squished panel from a
            // transient bad DPR reading, or just a misconfigured layout) —
            // clamped here rather than left negative, since this crosses into
            // Rust as a `u32` and a negative value would throw and drop the
            // whole tick's panel/gaps update, not just this one (issue #525
            // bug #4).
            const freeW = Math.max(0, ctx.screen_width - gaps.left - gaps.right);
            const freeH = Math.max(0, ctx.screen_height - gaps.top - gaps.bottom);
            const frame = __workspaces_layout(lastWorkspaces.wrapperTree, freeW, freeH, misplaced);
            panels = panels.concat(
                frame.panels.map((p) => ({ ...p, x: p.x + freeX, y: p.y + freeY }))
            );
            gaps = {
                left: gaps.left + frame.gaps.left,
                right: gaps.right + frame.gaps.right,
                top: gaps.top + frame.gaps.top,
                bottom: gaps.bottom + frame.gaps.bottom,
            };
        }
        if (module) useDispatch(module, { gaps });
        return panels;
    };
    // Declaration only, like <Panel>: <Workspaces> reads the render-prop's return
    // value and hands it to the native half. `Contents` is the placeholder the
    // wrapper renders in place of the real tiled workspace area — a plain div
    // carrying a marker `measure_content_rect` (`src/workspaces.rs`) looks for.
    globalThis.Contents = (props) => ({ ...props, type: "div", "data-tauler-workspaces-content": true });
    globalThis.Workspaces = ({ children }) => {
        const render = Array.isArray(children) ? children[0] : children;
        if (typeof render !== "function") {
            throw new Error("<Workspaces> needs one function child: {(Contents) => <Wrapper>...}");
        }
        return { __workspaces: true, wrapperTree: render(globalThis.Contents) };
    };
    // Handlers that are functions cannot cross the JSON boundary, so they stay here
    // and the tree carries `{$handler: n}` instead (ADR 0021). Every tick
    // starts again from the ones module scope registered; a drag holds its own reference
    // in __tauler_captured, so dropping the rest is safe mid-gesture.
    globalThis.__tauler_handlers = [];
    globalThis.__tauler_captured = null;
    // Only real elements. A component's props are its own — turning `on_change` into
    // a handler id would hand <Slider> an object where it expects a function.
    // Park a function in the registry and hand back the reference the tree carries.
    // Anything that is not a function passes through, so a plain intent array is left
    // exactly as written. A JS shim that calls a Rust component directly has to use
    // this itself — those props never pass through `h`.
    globalThis.__tauler_handler_ref = (fn) =>
        typeof fn === "function" ? { $handler: __tauler_handlers.push(fn) - 1 } : fn;
    globalThis.__tauler_register_handlers = (type, props) => {
        if (typeof type !== "string" || !props) return props;
        let out = null;
        for (const key in props) {
            if (key.startsWith("on_") && typeof props[key] === "function") {
                out = out ?? { ...props };
                out[key] = __tauler_handler_ref(props[key]);
            }
        }
        return out ?? props;
    };
    globalThis.__tauler_capture_handler = (id) => {
        __tauler_captured = __tauler_handlers[id] ?? null;
    };
    globalThis.__tauler_release_handler = () => { __tauler_captured = null; };
    // `id < 0` means the captured one, which outlives the tick it was registered in.
    // A handler may return one intent or several; downstream only ever sees an array.
    // Every handler's return passes through here, a control's `on_change` included, so
    // this is where an Intent that was built and not returned is noticed.
    globalThis.__tauler_intents = (out) => {
        if (out === undefined && __tauler_built !== null) __tauler_warn_unreturned(__tauler_built);
        // A control's own handler passes through here again after its `on_change` did.
        __tauler_built = null;
        return out == null ? null : (Array.isArray(out) ? out : [out]);
    };
    // The last Intent a Dispatch handle built in the handler or render now running.
    globalThis.__tauler_built = null;
    // The event types and Channels already warned about: a drag would repeat it per motion.
    globalThis.__tauler_warned_unreturned = new Set();
    globalThis.__tauler_warn_unreturned = ({ channel, event }) => {
        const key = JSON.stringify([event.type, channel]);
        if (__tauler_warned_unreturned.has(key)) return;
        __tauler_warned_unreturned.add(key);
        const message = `a handler built an event but returned nothing, so "${event.type}" was not sent to `
            + `"${channel}": return it, or return [] if that was on purpose`;
        // A page has no `warn`, and QuickJS has no `console`.
        if (typeof warn === "function") warn(message);
        else console.warn(message);
    };
    // Rounding to a step is how a control keeps a drag to one message per distinct
    // value instead of one per pixel: a motion producing what was just sent is
    // skipped. `step` of 0 rounds nothing and only clears the float noise — binary
    // floating point turns 0.1 steps into 0.30000000000000004.
    globalThis.__tauler_snap = (v, step) =>
        Math.round((step > 0 ? Math.round(v / step) * step : v) * 1e6) / 1e6;
    // ---- State: issue #271 (see `src/state.rs`). ----
    //
    // DECISION: a Store is a JavaScript object written here, over six host functions
    // (`__tauler_state_declare/get/version/set/keys/drop`) and one number the host keeps
    // current (`__tauler_state_now`), and not a Rust-defined object type.
    // Reason: this string also runs on the browser's own engine (ADR 0027), where there
    // is no Rust to define one; the page supplies the same functions over a Map
    // (`tauler-web/js/state.js`).
    // Rejected: an rquickjs exotic class (0.14 has the hooks) — desktop only.
    //
    //   __tauler_store(default, identity, token)   // both added by the compile pass
    //     -> a Proxy over one state. Top-level `get` returns a number, string or
    //        boolean straight from the host; an object or array is converted once and
    //        reused until that key's version moves. Top-level `set` goes to the host.
    //
    // A Store's State identity is `<module>#<name>`, as the compile pass writes it
    // (`tauler-core/src/store_pass.rs`), so renaming a Store's variable resets that
    // state and no other (`renaming_a_stores_const_resets_that_store_and_no_other` in
    // `src/app.rs`).
    //
    // DECISION: the name is `store`, and a layout file gets it with
    // `import { store } from "tauler"`, not as a global like `useDispatch`. Reason: the
    // import gives TypeScript a place to find the types. Exactness of the compile pass
    // does not argue either way: it tells tauler's `store` from a file's own by scope
    // analysis. Rejected: a global.
    //
    // DECISION: the module `"tauler"` is the one line of source in `TAULER_MODULE_JS`
    // below, which re-exports `__tauler_store` from this string. Each host only has to
    // make the specifier resolve to that source: a resolver and loader pair on a
    // desktop (`TaulerModule` in `src/jsx.rs`), an import-map entry and a file in a
    // page (`tauler-docgen/src/web.rs`). Reason: the function itself stays in the one
    // string both engines run (ADR 0027), so the module cannot differ between them.
    // Tests: `store_import_resolves_in_every_runtime` and `store_is_not_on_global_this`
    // in `src/jsx.rs`. Rejected: a native rquickjs module (`ModuleDef`) — desktop only,
    // and the page would need a second definition of `store`.
    //
    // DECISION: `store` called without an identity throws here; that is a call the
    // compile pass did not write (through an alias, `const s = store; s({})`). A call
    // with an identity the pass did not write is refused by the host, which is the
    // only place that knows the token: see `tauler-core/src/store_pass.rs`. Tests:
    // `store_through_an_alias_throws_at_load` and
    // `store_called_with_a_hand_written_identity_is_refused` in `src/jsx.rs`.
    //
    // What the host supplies:
    //   __tauler_state_declare(identity, default, token): stores `default` for an
    //          identity it has not seen, fills the keys a saved value lacks, and throws
    //          when `token` is not the one the compile pass was given
    //   __tauler_state_get(identity, key, have, same)
    //       -> a primitive as it is; `undefined` for a missing key; `same` (handed back
    //          untouched) when the key holds an object or array whose version is `have`;
    //          otherwise that object or array, freshly converted. A host that only
    //          reads answers from the default it was declared, under a version below
    //          zero, while no state is held under `identity` (`Defaults` in
    //          `src/jsx.rs`); `version` and `keys` answer the same way.
    //   __tauler_state_version(identity, key) -> the key's version; 0 for a missing key
    //   __tauler_state_set(identity, key, value) -> the key's version after the write;
    //          `undefined` as the value deletes the key. A host that only reads
    //          (the reconciler and draw runtimes) answers -1 for a write the layout's
    //          own evaluation makes, and stores nothing: this runtime then keeps the
    //          value until `__tauler_state_drop_unsaved`, which that host calls when
    //          the evaluation ends. It throws for a write from anywhere else.
    //          A write to a local Store that is not held is ignored, and the answer
    //          is the key's version as it stands (`LOCAL_IDENTITY_PREFIX` in
    //          `src/state.rs`).
    //   __tauler_state_keys(identity) -> the top-level keys
    //   __tauler_state_drop(identity): forgets one whole state (a local Store the
    //          last render did not declare). A host that only reads forgets the
    //          default it kept and changes no state.
    //   __tauler_state_now: the host's clock, set by the host before each handler and
    //          each render. It moves whenever any state changes, from any runtime.
    globalThis.__tauler_state_now = 0;
    // One record per nested value this runtime holds: `{ id, key, st, v, value, json,
    // touched }`. `json` is the value as it was when the host last agreed with it.
    // Every record handed out since the last flush, each once.
    globalThis.__tauler_state_touched = [];
    globalThis.__tauler_state_touch = (rec) => {
        if (!rec.touched) {
            rec.touched = true;
            __tauler_state_touched.push(rec);
        }
        return rec.value;
    };
    // Every state holding a write the host did not store (it answered -1).
    globalThis.__tauler_state_unsaved = [];
    // Forget every write the host did not store: the next read asks the host again.
    globalThis.__tauler_state_drop_unsaved = () => {
        const unsaved = __tauler_state_unsaved;
        for (let i = 0; i < unsaved.length; i++) {
            const st = unsaved[i];
            st.at = -1;
            for (const [key, rec] of st.cache) if (rec.v < 0) st.cache.delete(key);
        }
        unsaved.length = 0;
    };
    // This runtime wrote `st` and the host answered with version `v`. One step past
    // the clock means nobody else wrote in between, so what `st` mirrors still stands.
    // Below zero means the host stored nothing: the clock did not move, and the mirror
    // is the only place the value is.
    globalThis.__tauler_state_wrote = (st, v) => {
        if (v < 0) __tauler_state_unsaved.push(st);
        if (v <= __tauler_state_now) return;
        if (v === __tauler_state_now + 1 && st.at === __tauler_state_now) st.at = v;
        __tauler_state_now = v;
    };
    // After a handler or a render that returned: a nested value changed in place
    // (`desk.items.push(x)`) never passed through the Proxy, so each one handed out is
    // serialized and compared with what it was, and written to the host when it differs.
    globalThis.__tauler_state_flush = () => {
        // An Intent a render built is not one the next handler forgot to return.
        __tauler_built = null;
        const touched = __tauler_state_touched;
        for (let i = 0; i < touched.length; i++) {
            const rec = touched[i];
            rec.touched = false;
            // Replaced by a top-level write since it was handed out: not the state.
            if (rec.st.cache.get(rec.key) !== rec) continue;
            const json = JSON.stringify(rec.value);
            if (json !== rec.json) {
                rec.v = __tauler_state_set(rec.id, rec.key, rec.value);
                rec.json = json;
                __tauler_state_wrote(rec.st, rec.v);
            }
        }
        touched.length = 0;
        // A render, not a handler: the local Stores it did not declare are dropped.
        if (__tauler_local.pending !== null) __tauler_local_settle();
    };
    // After a handler or a render that threw: the host rolls its values back (which
    // moves its clock, so every mirror is refilled), and every nested value handed out
    // may hold half a change, so none is kept.
    globalThis.__tauler_state_abort = () => {
        // What threw never reached `__tauler_intents`, which would have cleared this.
        __tauler_built = null;
        const touched = __tauler_state_touched;
        for (let i = 0; i < touched.length; i++) {
            const rec = touched[i];
            rec.touched = false;
            if (rec.st.cache.get(rec.key) === rec) rec.st.cache.delete(rec.key);
        }
        touched.length = 0;
        // A render that threw drops nothing; the next render forgets what it declared.
        __tauler_local.pending = null;
        // One the host stopped skipped the `finally` that puts these back.
        __tauler_local.phase = 0;
        __tauler_local.depth = 0;
    };
    // The identities `store` declared while this runtime's modules loaded, in order:
    // the shared Stores. A local Store is declared by a render and is not here
    // (`__tauler_state_declared` in `local_store.rs` lists both).
    globalThis.__tauler_state_identities = [];
    // `store`, as a layout file calls it once the compile pass has added the last two
    // arguments. A declaration at the top level of a module (`<module>#<const>`) is
    // declared to the host, which keeps a saved value and takes `initial` only for
    // what is missing: one call per identity, because a module runs once. A
    // declaration inside a function is a local Store: the pass makes it a call of
    // `__tauler_local_store` (`tauler-core/src/local_store.rs`), not of this.
    globalThis.__tauler_store = (initial, identity, token) => {
        if (typeof identity !== "string")
            throw new Error("store() must be the whole value of a const: `const name = store({...})`");
        __tauler_state_declare(identity, initial ?? {}, token);
        __tauler_state_identities.push(identity);
        return __tauler_state_proxy(identity);
    };
    // A Proxy over the state the host holds under `identity`, which is declared.
    globalThis.__tauler_state_proxy = (identity) => {
        const st = {
            // key -> record, for every nested value this runtime has converted.
            cache: new Map(),
            // key -> primitive | record | undefined (no such key), valid while the
            // host's clock is `at`.
            mirror: new Map(),
            at: -1,
            keys: null,
        };
        const { cache, mirror } = st;
        const record = (key, value, v) => {
            const json = JSON.stringify(value);
            const rec = { id: identity, key, st, touched: false, value, v, json };
            cache.set(key, rec);
            mirror.set(key, rec);
            return rec;
        };
        // Before the mirror is read or written: empty it when the clock has moved.
        const refresh = () => {
            if (st.at !== __tauler_state_now) {
                mirror.clear();
                st.keys = null;
                st.at = __tauler_state_now;
            }
        };
        const read = (key) => {
            refresh();
            const hit = mirror.get(key);
            if (hit !== undefined || mirror.has(key)) {
                return hit !== null && typeof hit === "object"
                    ? __tauler_state_touch(hit)
                    : hit;
            }
            const rec = cache.get(key);
            const got = __tauler_state_get(identity, key, rec ? rec.v : -1, cache);
            if (got === cache) {
                mirror.set(key, rec);
                return __tauler_state_touch(rec);
            }
            if (got === null || typeof got !== "object") {
                if (rec) cache.delete(key);
                mirror.set(key, got);
                return got;
            }
            return __tauler_state_touch(
                record(key, got, __tauler_state_version(identity, key)),
            );
        };
        const write = (key, value) => {
            const v = __tauler_state_set(identity, key, value);
            refresh();
            if (v < 0) {
                // The host will not list a key it did not store.
                const rest = keys().filter((k) => k !== key);
                st.keys = value === undefined ? rest : [...rest, key].sort();
            } else {
                st.keys = null;
            }
            if (value === null || typeof value !== "object") {
                cache.delete(key);
                mirror.set(key, value);
            } else {
                // The author still holds `value` and may change it after assigning it.
                __tauler_state_touch(record(key, value, v));
            }
            __tauler_state_wrote(st, v);
        };
        const keys = () => {
            refresh();
            if (st.keys === null) st.keys = __tauler_state_keys(identity);
            return st.keys;
        };
        // Whether `key` exists, without converting or handing out a nested value: from
        // the mirror while it stands, otherwise from the key's version (0: no such key).
        const has = (key) => {
            if (st.at === __tauler_state_now) {
                const hit = mirror.get(key);
                if (hit !== undefined) return true;
                if (mirror.has(key)) return false;
            }
            return __tauler_state_version(identity, key) !== 0;
        };
        return new Proxy({}, {
            get: (_, key) => (typeof key === "string" ? read(key) : undefined),
            set: (_, key, value) => {
                if (typeof key !== "string") return false;
                write(key, value);
                return true;
            },
            has: (_, key) => typeof key === "string" && has(key),
            deleteProperty: (_, key) => {
                if (typeof key === "string") write(key, undefined);
                return true;
            },
            ownKeys: keys,
            getOwnPropertyDescriptor: (_, key) => {
                const value = typeof key === "string" ? read(key) : undefined;
                return value === undefined
                    ? undefined
                    : { value, writable: true, enumerable: true, configurable: true };
            },
        });
    };
    globalThis.__tauler_invoke_handler = (id, pointer) => {
        const fn = id < 0 ? __tauler_captured : __tauler_handlers[id];
        if (typeof fn !== "function") return null;
        return __tauler_intents(fn(pointer));
    };
    // Normalizes JSX children into a flat, order-preserved array — the
    // shape every config-format wrapper (ADR 0041) needs before it can
    // decide what to do with them. `.flat(Infinity)` absorbs a `.map()`'s
    // nested array; the filter drops the holes JSX itself produces from a
    // conditional (`{cond && <X/>}` evaluates to `false` when `cond` is
    // falsy). Throwing on anything else is deliberate: a bare string or
    // number slipping through (stray text, whitespace between elements)
    // would otherwise reach a wrapper's `key`/`combine` as a marker with no
    // properties, producing corrupted output several calls away from the
    // actual mistake — this turns that into an error at the mistake itself.
    globalThis.flattenChildren = (children) => {
        const flat = (Array.isArray(children) ? children : [children]).flat(Infinity);
        return flat.filter((c) => {
            if (c === null || c === false || c === undefined) return false;
            if (typeof c !== 'object') {
                throw new Error(
                    'flattenChildren: expected a marker object, got ' + JSON.stringify(c) +
                    ' — stray text or whitespace between elements is not a valid child here'
                );
            }
            return true;
        });
    };
    // Groups `items` by `key(item)`, folding each group through `combine`
    // (ADR 0041). `combine` sees `undefined` on a key's first occurrence —
    // a `Map` already returns that from `.get()` on a missing key, and
    // already preserves a key's original position when `.set()` updates
    // it — so this is the whole mechanism, no separate "have we seen this
    // key" bookkeeping needed.
    //
    // There is deliberately no default `combine`: whether a second item
    // sharing a key replaces the first, extends it, or should never happen
    // is specific to the target format (rofi replaces per property,
    // systemd's `Environment=` accumulates), and a shared default would be
    // right for some formats and silently wrong for others.
    globalThis.collate = (items, key, combine) => {
        const buckets = new Map();
        for (const item of items) {
            const k = key(item);
            buckets.set(k, combine(buckets.get(k), item));
        }
        return buckets;
    };
    // A Unit factory for one external text file (ADR 0040). `path` is the
    // key, `render()` is called fresh every time the declared value is
    // needed, and `observe` reads the file back with builtins that already
    // exist (`read`/`exists`) — this is boilerplate factored out of a Unit
    // definition, not a new capability: nothing here `unit()`, `sh`, `read`
    // and `exists` couldn't already do by hand (see the docs' first draft
    // of this example, before `ConfigFile` existed).
    //
    // `apply`, if given, runs after every write with the path and the text
    // just written — the hook for a target that has to be told, unlike
    // rofi, which reads its file fresh on every launch. It is ordinary
    // JavaScript closed over by `write`, not an Item prop, because a prop
    // is serialised into the hook-dispatch batch (ADR 0034) and a function
    // does not survive that crossing.
    //
    // `value` tells the declared side from the observed side by shape:
    // `observe` always returns `{content}`, and a declared `<ConfigFile/>`
    // never has one (it takes no props), so the branch is exact rather
    // than a heuristic.
    //
    // Convergence tracks `apply` succeeding, not just the file's content,
    // whenever `apply` is given: `write()` writes `${path}.applied` with
    // `hash(rendered)` only *after* `apply()` returns without throwing,
    // and `value` folds that marker into the observed side — stale,
    // missing, or mismatched means `apply` didn't run to completion last
    // time, so the diff sees a real mismatch and retries `write`/`apply`
    // next Sweep instead of treating "file already matches" as done. Since
    // both catch sites that guard a hook throw (`call_unit_projection`,
    // `dispatch_unit_hook` — `src/jsx.rs`) stop execution at the throw, the
    // marker line after `apply()` simply never runs on failure — no
    // explicit error handling needed here. No-op, byte for byte, when
    // `apply` isn't given: `!apply` short-circuits before any marker I/O.
    //
    // `mkdir -p` before every write: a fresh install with no prior
    // `~/.config/<app>/` would otherwise fail every Sweep until something
    // else creates the directory — most apps only create their own config
    // directory on first launch, which a `ConfigFile`-only setup never
    // triggers.
    //
    // Write-to-temp-then-`mv`, not `printf > path` in place: the in-place
    // form truncates the existing inode, so a reader (a launcher re-reading
    // its theme on every launch, e.g. rofi) that opens the file mid-write
    // can observe a partial write. `mv -f` within the same directory is a
    // `rename(2)`, which POSIX guarantees is atomic — a reader always sees
    // either the whole old file or the whole new one, never a partial one.
    // Two caveats travel with this, deliberately not solved here because
    // neither has a live target in this repo today: a `rename` swaps the
    // inode, so a watcher that tracks the original inode rather than the
    // path (Qt's `QFileSystemWatcher` does this) silently stops firing
    // after the first atomic write, until something re-registers it; and on
    // an SELinux-enforcing system, the freshly-created temp file can pick up
    // a broader directory-default label than the file it replaces, which
    // only shows up in `audit.log`, not anywhere `ConfigFile` reads.
    //
    // `mode`, when given, is `chmod`'d onto the *temp* file before the
    // `mv`, not onto `path` after it — so a hardened permission (`chmod
    // 600` for a target holding secrets) is never briefly absent at `path`
    // between the rename and a follow-up chmod. Omitted, a freshly-created
    // temp file keeps the default umask, same as `printf > path` always did
    // for a file that didn't already exist.
    //
    // No `exit`/`exitOne`, and it is NOT addable the way `<Light>`'s "drop
    // it and tauler stops managing it" phrasing might suggest: `key: () =>
    // path` makes every `ConfigFile()` its own `unit()` with exactly one
    // possible item, and `exit` only ever fires for an item missing from a
    // batch that is otherwise still present — `__tauler_collect_units`
    // (`src/jsx.rs`) builds `batches` by walking the CURRENT render tree, so
    // a unit type with zero instances anywhere in it this Sweep gets no
    // batch at all, and nothing calls `observe()` for it to diff against.
    // Confirmed by direct test: even `<Light>` itself does not fire `exit`
    // when its one and only declared instance is removed — only when one of
    // *several* coexisting instances of the same unit type disappears while
    // others remain. So a dropped `<ConfigFile/>`'s file is not just
    // deliberately not deleted, it is currently undetectable by any hook —
    // there is no signal to add here without a deeper change to how the
    // reconciler tracks unit types across Sweeps, which this is not.
    globalThis.ConfigFile = ({ path, render, apply, mode }) => {
        // A path is config, and config gets to be written the way a person
        // writes it in a shell — the same convention `expand_tilde` already
        // gives `theme.file`, `fonts.extra` and a Service's `bin`
        // (`src/config.rs`). `HOME` is a captured constant, not a live read,
        // so this costs nothing beyond a string check.
        if (path.startsWith('~/')) path = HOME + path.slice(1);
        const appliedMarker = `${path}.applied`;
        function write() {
            const rendered = render();
            if (mode) {
                sh`mkdir -p $(dirname ${path}) && printf '%s' ${rendered} > ${path}.new.$$ && chmod ${mode} ${path}.new.$$ && mv -f ${path}.new.$$ ${path}`;
            } else {
                sh`mkdir -p $(dirname ${path}) && printf '%s' ${rendered} > ${path}.new.$$ && mv -f ${path}.new.$$ ${path}`;
            }
            if (apply) {
                apply(path, rendered);
                sh`printf '%s' ${hash(rendered)} > ${appliedMarker}`;
            }
        }
        const wasApplied = (content) =>
            !apply || (exists(appliedMarker) && read(appliedMarker) === hash(content));
        return unit({
            key: () => path,
            value: (f) =>
                'content' in f
                    ? { content: f.content, applied: wasApplied(f.content) }
                    : { content: render(), applied: true },
            reconciler: optativeSet({
                observe: () => (exists(path) ? [{ content: read(path) }] : []),
            }),
            enterOne: write,
            updateOne: write,
        });
    };
    // Declaration only: the image names a Picture the draw runtime makes later
    // (see `src/d3_figure`), so `draw` never runs here — it is handed to
    // `registerFigure`, which the render runtime ignores and the draw runtime
    // keeps. `key` is how tauler tells that nothing changed and skips the
    // redraw, so it is required; so are a numeric width and height, the size
    // it is drawn at. The Picture's name is the key plus that size, appended
    // last (`cpu@248x100`), so a resized figure names a new Picture. An
    // object/array key is first replaced by `json-` and 16 hex digits of the
    // sha256 of its JSON (`__tauler_sha256`, which every QuickJS runtime and
    // the page provide); a primitive key stays `String(key)`. `draw` gets that
    // name as `{ name }`, for ids that must differ per figure.
    globalThis.D3Figure = ({ key, width, height, draw }) => {
        if (key === undefined || key === null || key === "") {
            throw new Error("<D3Figure> needs a key: it is how tauler tells that nothing changed and skips the redraw");
        }
        const isSize = (n) => typeof n === "number" && Number.isFinite(n) && n > 0;
        if (!isSize(width) || !isSize(height)) {
            throw new Error("<D3Figure> needs a numeric width and height (numbers greater than 0, not strings): it is the size the figure is drawn at");
        }
        // The key must survive JSON unchanged, or two different keys could hash
        // the same: refuse anything JSON drops or mangles, naming where it is.
        // `ancestors` holds only the objects above `v`, so a value reached twice
        // without a cycle is fine. Arrays are walked by index so holes show up.
        // A valid key is the normal case and is walked every Tick, so the walk
        // allocates nothing per node: it returns null, or what is wrong plus the
        // steps to it, which are only filled in as a failure unwinds.
        const hasOwn = Object.prototype.hasOwnProperty;
        const findLossy = (v, ancestors) => {
            if (v === null || typeof v === "string" || typeof v === "boolean") return null;
            if (typeof v === "number") return Number.isFinite(v) ? null : { what: String(v), steps: [] };
            if (typeof v !== "object") return { what: v === undefined ? "undefined" : "a " + typeof v, steps: [] };
            const proto = Object.getPrototypeOf(v);
            if (proto !== Object.prototype && proto !== Array.prototype && proto !== null) {
                return { what: "a " + ((proto && proto.constructor && proto.constructor.name) || "non-plain object"), steps: [] };
            }
            if (ancestors.includes(v)) return { what: "a cycle", steps: [] };
            ancestors.push(v);
            let found = null;
            if (Array.isArray(v)) {
                for (let i = 0; i < v.length && !found; i++) {
                    found = findLossy(v[i], ancestors);
                    if (found) found.steps.unshift(i);
                }
            } else {
                for (const k in v) {
                    if (!hasOwn.call(v, k)) continue;
                    found = findLossy(v[k], ancestors);
                    if (found) { found.steps.unshift(k); break; }
                }
            }
            ancestors.pop();
            return found;
        };
        // A number key (even NaN) keeps `String(key)`, which loses nothing, so
        // it is not walked. Every other key is: a string or boolean passes, and
        // a whole-key function, symbol, bigint or non-plain object is refused,
        // since `String()` names every `Symbol()` alike, two closures by their
        // source alone and every `Map` as `[object Map]`.
        const lossy = typeof key === "number" ? null : findLossy(key, []);
        if (lossy) {
            const path = lossy.steps.map((s) =>
                typeof s === "number" ? "[" + s + "]"
                : /^[A-Za-z_$][\w$]*$/.test(s) ? "." + s
                : "[" + JSON.stringify(s) + "]").join("");
            throw new Error("<D3Figure> key can't hold " + lossy.what + " (at key" + path + "): it is hashed as JSON, which would drop or change it");
        }
        // An object/array key is named by a hash of its JSON, since `String()`
        // gives every object the same `[object Object]`.
        const keyName = typeof key === "object"
            ? "json-" + __tauler_sha256(JSON.stringify(key)).slice(0, 16)
            : String(key);
        const name = keyName + "@" + width + "x" + height;
        registerFigure(name, width, height, draw);
        return { type: "img", src: "tauler:picture/" + name, style: { width, height } };
    };
    // Deprecated: `useService` as a render prop, from when a Service was called a Module.
    // Kept until the layout files that say `<Module>` are migrated.
    globalThis.Module = ({ bin, children, ...rest }) => {
        const child = Array.isArray(children) ? children[0] : children;
        if (typeof child === 'function') return child(...useService(bin, rest));
        return { "bin@": bin, ...rest };
    };
"#,
    crate::local_store::local_store_js!()
);

/// The specifier a layout file imports `store` from.
pub const TAULER_MODULE: &str = "tauler";

/// The whole source of the module [`TAULER_MODULE`] names, in every engine (the
/// `DECISION` in [`JSX_GLOBALS_JS`] says why it is source). The call is forwarded and
/// not bound at import: a page may load this module before it evaluates
/// [`JSX_GLOBALS_JS`].
pub const TAULER_MODULE_JS: &str =
    "export const store = (...args) => globalThis.__tauler_store(...args);\n";
