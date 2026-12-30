//! TypeScript definitions of everything a layout file can reach, so that a type
//! checker and an editor know what tauler provides.
//!
//! Two halves. The `@ui/*` modules are generated from the components' own Rust
//! signatures, so a prop cannot be added without appearing here. Everything else is
//! `globals.d.ts`, written by hand, because those are JavaScript functions whose types
//! are written down nowhere else.
//!
//! The definitions are meant for JavaScript checked with `strict` off: a layout file
//! carries no type annotations, and what a stream returns is `any`.

use std::fmt;

use crate::ui::registry::{web_module_paths, WEB_COMPONENTS};
use crate::ui::Node;

/// The hand-written half: globals, elements, and the modules that are not components.
const GLOBALS: &str = include_str!("globals.d.ts");

/// How a Rust prop type is written in TypeScript. A prop type without this does not
/// compile, so no component can end up with a prop of unknown type.
pub trait TypeScript {
    /// Whether a layout file may leave the prop out.
    const OPTIONAL: bool = false;

    fn name() -> String;

    /// The type of a `Vec` of these.
    fn list_name() -> String {
        format!("{}[]", Self::name())
    }
}

macro_rules! typescript_name {
    ($($rust:ty => $name:literal),* $(,)?) => {
        $(impl TypeScript for $rust {
            fn name() -> String {
                $name.to_string()
            }
        })*
    };
}

typescript_name! {
    f32 => "number",
    f64 => "number",
    u32 => "number",
    bool => "boolean",
    String => "string",
    serde_json::Value => "any",
}

impl TypeScript for Node {
    fn name() -> String {
        "TaulerNode".to_string()
    }

    /// `TaulerNode` already covers several children as well as one.
    fn list_name() -> String {
        Self::name()
    }
}

impl<T: TypeScript> TypeScript for Option<T> {
    const OPTIONAL: bool = true;

    fn name() -> String {
        match T::name() {
            // `any` already includes `null`.
            any if any == "any" => any,
            name => format!("{name} | null"),
        }
    }

    /// Without the parentheses, `[]` would apply to `null` alone.
    fn list_name() -> String {
        format!("({})[]", Self::name())
    }
}

/// Optional because `#[component]` gives a missing `Vec` prop an empty one.
impl<T: TypeScript> TypeScript for Vec<T> {
    const OPTIONAL: bool = true;

    fn name() -> String {
        T::list_name()
    }
}

/// One prop of a component, as `#[component]` reads it from the signature.
pub struct Prop {
    pub name: &'static str,
    pub ty: String,
    pub optional: bool,
}

impl Prop {
    pub fn new<T: TypeScript>(name: &'static str) -> Self {
        Prop {
            name,
            ty: T::name(),
            optional: T::OPTIONAL,
        }
    }
}

impl fmt::Display for Prop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mark = if self.optional { "?" } else { "" };
        write!(f, "{}{mark}: {}", self.name, self.ty)
    }
}

/// Where the props a layout file may pass to a component are written down.
pub enum PropsSource {
    /// The Rust signature.
    Rust(fn() -> Vec<Prop>),
    /// By hand, beside the shim: the shim takes other props than the Rust half.
    Shim(&'static str),
}

impl fmt::Display for PropsSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PropsSource::Rust(props) => {
                let props: Vec<String> = props().iter().map(Prop::to_string).collect();
                f.write_str(&props.join("; "))
            }
            PropsSource::Shim(props) => f.write_str(props),
        }
    }
}

/// The whole definitions file: the globals, then one module per `@ui/*` path.
pub fn definitions() -> String {
    let mut out = GLOBALS.to_string();
    for module in web_module_paths() {
        out.push_str(&format!("declare module \"{module}\" {{\n"));
        for c in WEB_COMPONENTS.iter().filter(|c| c.module_path == module) {
            out.push_str(&format!(
                "  export function {}(props: {{ {} }}): TaulerNode;\n",
                c.export_name, c.props
            ));
        }
        out.push_str("}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::registry::WEB_COMPONENTS;

    /// The line declaring `component`, looked up inside its own module.
    fn declaration(module: &str, component: &str) -> String {
        let definitions = definitions();
        let opening = format!("declare module \"{module}\" {{\n");
        assert_eq!(
            definitions.matches(&opening).count(),
            1,
            "{module} should be declared exactly once"
        );
        let (_, rest) = definitions.split_once(&opening).unwrap();
        let (body, _) = rest.split_once("\n}").expect("module is never closed");
        body.lines()
            .find(|line| line.starts_with(&format!("  export function {component}(")))
            .unwrap_or_else(|| panic!("{module} does not export {component}:\n{body}"))
            .to_string()
    }

    /// The names in a `separator`-separated list, each ending at the first of `:`, `=`, `?`.
    fn names(list: &str, separator: char) -> Vec<&str> {
        let mut names: Vec<&str> = list
            .split(separator)
            .map(|entry| entry.split([':', '=', '?']).next().unwrap().trim())
            .filter(|name| !name.is_empty())
            .collect();
        names.sort_unstable();
        names
    }

    fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
        let (_, rest) = text.split_once(start).expect(start);
        rest.split_once(end).expect(end).0
    }

    #[test]
    fn definitions_start_with_the_handwritten_globals() {
        assert!(definitions().starts_with(GLOBALS));
    }

    #[test]
    fn a_components_props_are_typed_from_its_rust_signature() {
        assert_eq!(
            declaration("@ui/badge", "Badge"),
            "  export function Badge(props: { children?: TaulerNode; variant?: string | null; class?: string | null }): TaulerNode;"
        );
        assert_eq!(
            declaration("@ui/progress", "Progress"),
            "  export function Progress(props: { value: number; color?: string | null; class?: string | null }): TaulerNode;"
        );
        assert_eq!(
            declaration("@ui/datatable", "DataTable"),
            "  export function DataTable(props: { columns?: { key: string; label: string; width?: number | null }[]; rows?: any }): TaulerNode;"
        );
    }

    #[test]
    fn every_public_component_is_declared_in_its_module_and_internal_ones_are_not() {
        for c in WEB_COMPONENTS {
            declaration(c.module_path, c.export_name);
        }
        let definitions = definitions();
        for internal in ["@ui/i3-layout", "@ui/test-multi"] {
            assert!(!definitions.contains(internal), "{internal} is declared");
        }
    }

    /// What a layout file passes to these reaches the shim, never the Rust signature.
    #[test]
    fn a_shimmed_component_declares_the_props_its_shim_reads() {
        for c in WEB_COMPONENTS {
            let Some(shim) = c.shim_js else { continue };
            let line = declaration(c.module_path, c.export_name);
            assert_eq!(
                names(between(&line, "(props: {", "}): TaulerNode;"), ';'),
                names(between(shim, "const {", "} = props"), ','),
                "{} declares other props than its shim reads",
                c.export_name
            );
            assert!(
                line.contains("on_change?: (value: number) => TaulerEvents"),
                "{line}"
            );
        }
    }
}
