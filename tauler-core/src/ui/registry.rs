//! Which components exist, and how each one reaches a JavaScript realm.
//!
//! Two realms, two tables: [`UI_COMPONENTS`] goes to `optative-script`, [`WEB_COMPONENTS`]
//! to the build step that generates the page's ES modules (ADR 0027). Both are hand-listed
//! because Rust cannot enumerate items carrying an attribute, and
//! `web_table_matches_quickjs_table` is what stops them drifting.

#[cfg(feature = "quickjs")]
pub use optative_script::EsEntry;

/// One component, as the browser needs to know it.
pub struct WebComponent {
    pub module_path: &'static str,
    pub export_name: &'static str,
    /// The global `import { X } from "<module_path>"` resolves to.
    pub global_name: &'static str,
    /// JavaScript that must run before `global_name` exists.
    pub shim_js: Option<&'static str>,
    pub props: PropsSource,
}

use crate::typescript::PropsSource;
use crate::ui::components::{
    badge::Badge,
    card::{Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle},
    icon::Icon,
    knob::{KNOB_SHIM_JS, KNOB_SHIM_PROPS},
    progress::Progress,
    scroll_area::{SCROLL_AREA_SHIM_JS, SCROLL_AREA_SHIM_PROPS},
    scroll_bar::{SCROLL_BAR_SHIM_JS, SCROLL_BAR_SHIM_PROPS},
    slider::{SLIDER_SHIM_JS, SLIDER_SHIM_PROPS},
    table::{datatable::DataTable, Table, TableBody, TableCell, TableHead, TableHeader, TableRow},
};
use crate::ui::UiComponent;

/// Every component the browser can import.
///
/// `i3_layout` is deliberately absent: it reads `ctx.screen_width` and emits `<panel>`
/// shell nodes, neither of which a page has (ADR 0026).
pub const WEB_COMPONENTS: &[WebComponent] = &[
    web::<Badge>("@ui/badge", "Badge", "__ui_badge"),
    web::<Card>("@ui/card", "Card", "__ui_card"),
    web::<Icon>("@ui/icon", "Icon", "__ui_icon"),
    web::<CardHeader>("@ui/card", "CardHeader", "__ui_card_header"),
    web::<CardTitle>("@ui/card", "CardTitle", "__ui_card_title"),
    web::<CardDescription>("@ui/card", "CardDescription", "__ui_card_description"),
    web::<CardContent>("@ui/card", "CardContent", "__ui_card_content"),
    web::<CardFooter>("@ui/card", "CardFooter", "__ui_card_footer"),
    web::<DataTable>("@ui/datatable", "DataTable", "__ui_data_table"),
    WebComponent {
        module_path: "@ui/knob",
        export_name: "Knob",
        global_name: "__tauler_knob",
        shim_js: Some(KNOB_SHIM_JS),
        props: PropsSource::Shim(KNOB_SHIM_PROPS),
    },
    web::<Progress>("@ui/progress", "Progress", "__ui_progress"),
    WebComponent {
        module_path: "@ui/scroll-area",
        export_name: "ScrollArea",
        global_name: "__tauler_scroll_area",
        shim_js: Some(SCROLL_AREA_SHIM_JS),
        props: PropsSource::Shim(SCROLL_AREA_SHIM_PROPS),
    },
    WebComponent {
        module_path: "@ui/scroll-bar",
        export_name: "ScrollBar",
        global_name: "__tauler_scroll_bar",
        shim_js: Some(SCROLL_BAR_SHIM_JS),
        props: PropsSource::Shim(SCROLL_BAR_SHIM_PROPS),
    },
    WebComponent {
        module_path: "@ui/slider",
        export_name: "Slider",
        global_name: "__tauler_slider",
        shim_js: Some(SLIDER_SHIM_JS),
        props: PropsSource::Shim(SLIDER_SHIM_PROPS),
    },
    web::<Table>("@ui/table", "Table", "__ui_table"),
    web::<TableHeader>("@ui/table", "TableHeader", "__ui_table_header"),
    web::<TableBody>("@ui/table", "TableBody", "__ui_table_body"),
    web::<TableRow>("@ui/table", "TableRow", "__ui_table_row"),
    web::<TableHead>("@ui/table", "TableHead", "__ui_table_head"),
    web::<TableCell>("@ui/table", "TableCell", "__ui_table_cell"),
];

const fn web<C: UiComponent>(
    module_path: &'static str,
    export_name: &'static str,
    global_name: &'static str,
) -> WebComponent {
    WebComponent {
        module_path,
        export_name,
        global_name,
        shim_js: None,
        props: PropsSource::Rust(C::props),
    }
}

/// The shims, run once after the wasm exports are on `globalThis` and before any layout
/// module is imported. The same source the QuickJS side evaluates.
pub fn web_bootstrap_js() -> String {
    WEB_COMPONENTS
        .iter()
        .filter_map(|c| c.shim_js)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every `@ui/*` path, once each.
pub fn web_module_paths() -> Vec<&'static str> {
    let mut modules: Vec<&'static str> = WEB_COMPONENTS.iter().map(|c| c.module_path).collect();
    modules.sort_unstable();
    modules.dedup();
    modules
}

/// The ES modules `@ui/*` resolve to in a browser, as `(specifier, source)`.
///
/// One per `module_path`, so a layout file's `import { Card } from "@ui/card"` works
/// unaltered. The same shape `optative-script` synthesises for QuickJS, written as files
/// because a page has no module loader to hook — only an import map.
pub fn web_module_sources() -> Vec<(String, String)> {
    web_module_paths()
        .into_iter()
        .map(|module| {
            let mut names: Vec<&str> = Vec::new();
            let mut source = String::new();
            for c in WEB_COMPONENTS.iter().filter(|c| c.module_path == module) {
                source.push_str(&format!(
                    "const {} = globalThis.{};\n",
                    c.export_name, c.global_name
                ));
                names.push(c.export_name);
            }
            source.push_str(&format!("export {{ {} }};\n", names.join(", ")));
            (module.to_string(), source)
        })
        .collect()
}

#[cfg(feature = "quickjs")]
use crate::ui::components::{
    badge::__UI_ENTRY_BADGE,
    card::{
        __UI_ENTRY_CARD, __UI_ENTRY_CARD_CONTENT, __UI_ENTRY_CARD_DESCRIPTION,
        __UI_ENTRY_CARD_FOOTER, __UI_ENTRY_CARD_HEADER, __UI_ENTRY_CARD_TITLE,
    },
    i3_layout::__UI_ENTRY_I3_LAYOUT,
    icon::__UI_ENTRY_ICON,
    // The shims, not `__UI_ENTRY_KNOB`/`__UI_ENTRY_SLIDER`: each registers its own Rust
    // half, and `on_change` has to be resolved in JavaScript before Rust sees any props.
    knob::__UI_ENTRY_KNOB_SHIM,
    progress::__UI_ENTRY_PROGRESS,
    // The shims, not `__UI_ENTRY_SCROLL_AREA`/`__UI_ENTRY_SCROLL_BAR`: each registers
    // its own Rust half, and `on_change` has to be resolved in JavaScript before Rust
    // sees any props.
    scroll_area::__UI_ENTRY_SCROLL_AREA_SHIM,
    scroll_bar::__UI_ENTRY_SCROLL_BAR_SHIM,
    slider::__UI_ENTRY_SLIDER_SHIM,
    table::datatable::__UI_ENTRY_DATA_TABLE,
    table::{
        __UI_ENTRY_TABLE, __UI_ENTRY_TABLE_BODY, __UI_ENTRY_TABLE_CELL, __UI_ENTRY_TABLE_HEAD,
        __UI_ENTRY_TABLE_HEADER, __UI_ENTRY_TABLE_ROW,
    },
    test_multi::{__UI_ENTRY_BAR_WIDGET, __UI_ENTRY_FOO_WIDGET, __UI_ENTRY_PAIR_WIDGET},
};

#[cfg(feature = "quickjs")]
pub const UI_COMPONENTS: &[EsEntry] = &[
    __UI_ENTRY_BADGE,
    __UI_ENTRY_CARD,
    __UI_ENTRY_I3_LAYOUT,
    __UI_ENTRY_ICON,
    __UI_ENTRY_CARD_HEADER,
    __UI_ENTRY_CARD_TITLE,
    __UI_ENTRY_CARD_DESCRIPTION,
    __UI_ENTRY_CARD_CONTENT,
    __UI_ENTRY_CARD_FOOTER,
    __UI_ENTRY_DATA_TABLE,
    __UI_ENTRY_KNOB_SHIM,
    __UI_ENTRY_PROGRESS,
    __UI_ENTRY_SCROLL_AREA_SHIM,
    __UI_ENTRY_SCROLL_BAR_SHIM,
    __UI_ENTRY_SLIDER_SHIM,
    __UI_ENTRY_TABLE,
    __UI_ENTRY_TABLE_HEADER,
    __UI_ENTRY_TABLE_BODY,
    __UI_ENTRY_TABLE_ROW,
    __UI_ENTRY_TABLE_HEAD,
    __UI_ENTRY_TABLE_CELL,
    __UI_ENTRY_FOO_WIDGET,
    __UI_ENTRY_BAR_WIDGET,
    __UI_ENTRY_PAIR_WIDGET,
];

#[cfg(feature = "quickjs")]
pub fn register_ui_components<'js>(ctx: &rquickjs::Ctx<'js>) -> rquickjs::Result<()> {
    for entry in UI_COMPONENTS {
        (entry.register)(ctx)?;
    }
    Ok(())
}

#[cfg(all(test, feature = "quickjs"))]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Components the browser does not get, and why.
    const WEB_EXEMPT: &[&str] = &[
        // Reads `ctx.screen_width`, emits `<panel>` shell nodes (ADR 0026).
        "__ui_i3_layout",
        // Fixtures for the multi-component-per-module path, not real components.
        "__ui_foo_widget",
        "__ui_bar_widget",
        "__ui_pair_widget",
    ];

    /// The two tables are hand-listed, so nothing but this stops a component being added
    /// to one and forgotten in the other.
    #[test]
    fn web_table_matches_quickjs_table() {
        let exempt: HashSet<&str> = WEB_EXEMPT.iter().copied().collect();
        let quickjs: Vec<(&str, &str, &str)> = UI_COMPONENTS
            .iter()
            .filter(|e| !exempt.contains(e.global_name))
            .map(|e| (e.module_path, e.export_name, e.global_name))
            .collect();
        let mut web: Vec<(&str, &str, &str)> = WEB_COMPONENTS
            .iter()
            .map(|c| (c.module_path, c.export_name, c.global_name))
            .collect();

        let mut quickjs_sorted = quickjs.clone();
        quickjs_sorted.sort_unstable();
        web.sort_unstable();

        assert_eq!(
            quickjs_sorted, web,
            "WEB_COMPONENTS and UI_COMPONENTS disagree; add the component to both, or \
             list its global in WEB_EXEMPT with the reason"
        );
    }

    /// A shim's global only exists once its JavaScript has run, so a shimmed component
    /// without `shim_js` would resolve to `undefined` in the page.
    #[test]
    fn shimmed_components_carry_their_shim_source() {
        for c in WEB_COMPONENTS {
            if c.global_name.starts_with("__tauler_") {
                assert!(
                    c.shim_js.is_some(),
                    "{} exports the shim global {} but carries no shim source",
                    c.export_name,
                    c.global_name
                );
            }
        }
    }
}
