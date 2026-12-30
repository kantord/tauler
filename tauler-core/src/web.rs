//! What a browser can call.
//!
//! Glue only. The page assigns these onto `globalThis` under the names a layout file
//! expects, and the layout file then runs in the browser's own engine against the same
//! globals QuickJS gives it (ADR 0027).
//!
//! The Transport lives here rather than in JavaScript so the stream map has one
//! implementation whichever transport fills it — a subprocess on a desktop, a worker or a
//! socket in a page.

use std::cell::RefCell;
use std::collections::HashMap;

use serde::Serialize;
use serde_json::Value;
use wasm_bindgen::prelude::*;

thread_local! {
    static STREAM_VALUES: RefCell<HashMap<(String, Option<String>), String>> =
        RefCell::new(HashMap::new());
}

/// Convert to JavaScript as plain objects, not `Map`s.
///
/// `serde_wasm_bindgen` defaults to `Map`, which breaks quietly: the tree still renders,
/// because it goes straight back into Rust to be walked, but every JavaScript read of it —
/// a shim reaching for `props.on_change`, the runtime walking `node.children` — yields
/// `undefined`.
fn to_js<T: Serialize + ?Sized>(value: &T) -> Result<JsValue, JsValue> {
    let serializer = serde_wasm_bindgen::Serializer::new().serialize_maps_as_objects(true);
    Ok(value.serialize(&serializer)?)
}

/// Push a Stream value in, and say whether it changed. The whole of the Transport's write
/// side.
#[wasm_bindgen(js_name = taulerSetStreamValue)]
pub fn set_stream_value(bin: String, script: Option<String>, line: String) -> bool {
    STREAM_VALUES.with(|v| {
        let old = v.borrow_mut().insert((bin, script), line.clone());
        old.as_ref() != Some(&line)
    })
}

/// `globalThis.useStringStream`.
#[wasm_bindgen(js_name = taulerUseStringStream)]
pub fn use_string_stream(bin: String, script: Option<String>) -> String {
    STREAM_VALUES.with(|v| v.borrow().get(&(bin, script)).cloned().unwrap_or_default())
}

// DECISION (issue #271): on a page the Stores are the page's, in JavaScript
// (`tauler-web/js/state.js`), and nothing here holds them. No evaluator is built on
// this path — the page runs the layout on its own engine — so there is no constructor
// to hand a `StateStore` to. The page supplies the `__tauler_state_*` functions
// `globals.rs` documents over a Map, and runs every render and handler the way the
// desktop does (`withState`). An example reaches `store` as a layout file does:
// `tauler-docgen` puts it through the compile pass (`store_pass.rs`, `example_js` in
// `tauler-docgen/src/web.rs`) and the import map resolves `"tauler"` to the source in
// `globals::TAULER_MODULE_JS`. State lasts as long as the page; nothing is saved.
// Tests: `tests/page_state_test.rs` in the `tauler` crate runs `state.js` against the
// shared globals; `an_example_that_declares_a_store_gets_its_identity` and
// `the_import_map_resolves_tauler_to_its_module` in `tauler-docgen/src/web.rs`.
// Rejected: the desktop's `StateStore` compiled to wasm behind the same names,
// as the Transport's stream map is above — one implementation of "equal" and of
// rollback, but `StateStore` would have to move into this crate, and each read would
// cross into wasm and convert through `serde_wasm_bindgen`.
//
// RISK: `state.js` compares values as JSON text, the desktop as `serde_json` values,
// so two objects that differ only in key order are a change on a page and none on a
// desktop. No page test runs a Store in a real browser: no published example declares
// one, and an example's `# JSX` block is the body of its render function, where
// `store(...)` is refused.
// Kill: a published example needs a Store — then the example format gets a place for
// module-scope code, and `docs/tests` gets a spec that clicks it.
// Cost: small.

/// `globalThis.registerModule` — accepts and ignores.
///
/// On a desktop this is what makes tauler spawn a subprocess. A page's transports are
/// registered by whoever owns them, so the declaration tells it nothing it does not know.
#[wasm_bindgen(js_name = taulerRegisterModule)]
pub fn register_module(_bin: String, _props: JsValue) {}

/// `globalThis.__tauler_sha256`: the lowercase hex sha256 of `text`'s UTF-8 bytes. Synchronous
/// because the shared globals name a D3Figure's object key with it mid-render, where
/// `crypto.subtle`'s promise cannot be awaited.
#[wasm_bindgen(js_name = taulerSha256)]
pub fn sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `globalThis.__tauler_theme_color`, behind the shared `themeColor` global — the same Rust
/// QuickJS calls. The colours are the Mount's `ctx.theme` ([`theme_ctx`]).
#[wasm_bindgen(js_name = taulerThemeColor)]
pub fn theme_color(colors: JsValue, token: String, alpha: Option<f64>) -> Result<String, JsValue> {
    let colors: HashMap<String, String> = serde_wasm_bindgen::from_value(colors)?;
    Ok(crate::theme::resolver::theme_color(&colors, &token, alpha))
}

/// Rewrite a tree's theme tokens against the shipped default theme for one mode, as the desktop
/// does before rendering.
#[wasm_bindgen(js_name = taulerResolveTheme)]
pub fn resolve_theme(tree: JsValue, mode: &str) -> Result<JsValue, JsValue> {
    let mut tree: Value = serde_wasm_bindgen::from_value(tree)?;
    crate::theme::resolver::resolve_theme_tokens(&mut tree, &default_theme(mode));
    to_js(&tree)
}

/// `ctx.theme` for a Mount drawn in `mode`: the same default theme [`resolve_theme`] resolves
/// its classes against, so `themeColor` and `bg-primary` paint the same palette.
#[wasm_bindgen(js_name = taulerThemeCtx)]
pub fn theme_ctx(mode: &str) -> Result<JsValue, JsValue> {
    to_js(&default_theme(mode).ctx_json())
}

/// The shipped default theme for `mode`; anything but `"light"` is dark.
fn default_theme(mode: &str) -> crate::theme::Theme {
    match mode {
        "light" => crate::theme::builtin::default_for(crate::theme::ThemeMode::Light),
        _ => crate::theme::builtin::default_for(crate::theme::ThemeMode::Dark),
    }
}

/// A layout tree in, an [`crate::dom::Output`] envelope out.
#[wasm_bindgen(js_name = taulerRender)]
pub fn render(tree: JsValue) -> Result<JsValue, JsValue> {
    let tree: Value = serde_wasm_bindgen::from_value(tree)?;
    let out = crate::dom::render_output(&tree).map_err(|e| JsValue::from_str(&e.to_string()))?;
    to_js(&out)
}

/// The component shims, for the page to evaluate once after the exports are in place.
#[wasm_bindgen(js_name = taulerBootstrapJs)]
pub fn bootstrap_js() -> String {
    crate::ui::registry::web_bootstrap_js()
}

/// The globals a layout file is evaluated against — the same string `jsx.rs` gives QuickJS.
#[wasm_bindgen(js_name = taulerGlobalsJs)]
pub fn globals_js() -> String {
    crate::globals::JSX_GLOBALS_JS.to_string()
}

/// Diff declared Items against observed ones for one Unit — the identical
/// reconciliation a native Unit runs (`units_reconcile`, ADR 0037). No shell,
/// no second runtime: the caller already *is* the browser's own JS engine, so
/// `key`/`value`/`observe` stay plain JS and only the diff crosses into Rust.
///
/// `desired`/`observed` are arrays already projected to `{key, value, props,
/// order}` — the shape `units_reconcile::SweepItem` deserializes from.
/// Returns `{exit, update, enter}`, each ready to hand a hook straight.
#[wasm_bindgen(js_name = taulerReconcileUnit)]
pub fn reconcile_unit(desired: JsValue, observed: JsValue) -> Result<JsValue, JsValue> {
    let desired: Vec<crate::units_reconcile::SweepItem> = serde_wasm_bindgen::from_value(desired)?;
    let observed: Vec<crate::units_reconcile::SweepItem> =
        serde_wasm_bindgen::from_value(observed)?;
    let (exit, update, enter) = crate::units_reconcile::reconcile(desired, observed);
    to_js(&serde_json::json!({ "exit": exit, "update": update, "enter": enter }))
}
