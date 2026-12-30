//! The TypeScript project the checker is pointed at. Its files are served from memory, under
//! a directory that does not exist; every other path is read from disk.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use tsrs_vfs::wrapvfs::{self, Replacements};
use tsrs_vfs::FS;

const DIR: &str = "/tauler-type-check";
pub const TSCONFIG: &str = "/tauler-type-check/tsconfig.json";

/// How a layout file is to be read, in options any current TypeScript editor knows too.
pub fn language_options() -> Value {
    json!({
        "target": "esnext",
        "module": "esnext",
        "moduleResolution": "bundler",
        "lib": ["esnext"],
        "types": [],
        "jsx": "react",
        "jsxFactory": "h",
        "jsxFragmentFactory": "Fragment",
        "strict": false,
    })
}

fn tsconfig(layouts: &[PathBuf]) -> Value {
    let mut options = language_options();
    options["allowJs"] = json!(true);
    options["checkJs"] = json!(true);
    options["noEmit"] = json!(true);
    options["skipLibCheck"] = json!(true);
    // tauler loads every layout as a module, also one that imports and exports nothing.
    options["moduleDetection"] = json!("force");

    let mut files: Vec<_> = layouts.iter().map(|path| path.to_string_lossy()).collect();
    files.push("./tauler.d.ts".into());
    json!({
        "compilerOptions": options,
        "contentMappers": [{ "package": "./content-mapper" }],
        "files": files,
    })
}

/// TypeScript only knows content mappers as npm packages, so this is the manifest of one.
fn content_mapper_package() -> Value {
    json!({
        "name": "tauler-content-mapper",
        "version": env!("CARGO_PKG_VERSION"),
        "private": true,
        "typescript": {
            "contentMapper": {
                "exec": ["tauler-type-check", "content-mapper"],
                "extensions": [".op.mdx"],
            },
        },
    })
}

/// `disk`, plus a project that checks `layouts`.
pub fn overlay(disk: Arc<dyn FS>, layouts: &[PathBuf]) -> Arc<dyn FS> {
    let files = Arc::new(HashMap::from([
        (TSCONFIG.to_string(), tsconfig(layouts).to_string()),
        (
            format!("{DIR}/tauler.d.ts"),
            tauler_core::typescript::definitions(),
        ),
        (
            format!("{DIR}/content-mapper/package.json"),
            content_mapper_package().to_string(),
        ),
    ]));
    let is_ours = |path: &str| {
        path.strip_prefix(DIR)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };

    // tsrs only wraps a file system that lives as long as the process.
    let disk: &'static dyn FS = Box::leak(Box::new(disk));
    let replacements = Replacements {
        file_exists: Some(Box::new({
            let files = Arc::clone(&files);
            move |path| files.contains_key(path) || disk.file_exists(path)
        })),
        read_file: Some(Box::new({
            let files = Arc::clone(&files);
            move |path| files.get(path).cloned().or_else(|| disk.read_file(path))
        })),
        directory_exists: Some(Box::new(move |path| {
            let inside = format!("{}/", path.trim_end_matches('/'));
            files.keys().any(|file| file.starts_with(&inside)) || disk.directory_exists(path)
        })),
        realpath: Some(Box::new(move |path| {
            if is_ours(path) {
                path.to_string()
            } else {
                disk.realpath(path)
            }
        })),
        ..Replacements::default()
    };
    Arc::new(wrapvfs::wrap(disk, replacements))
}
