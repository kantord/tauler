//! `--write-types`: what an editor needs to check a layout file as it is typed.

use std::io;
use std::path::Path;

use serde_json::json;

/// Writes the type definitions next to `layout`, and an editor config if there is none.
pub fn write_types(layout: &Path) -> io::Result<()> {
    let dir = layout.parent().unwrap_or(layout);
    write(
        &dir.join("tauler.d.ts"),
        &tauler_core::typescript::definitions(),
    )?;

    let has_config = ["jsconfig.json", "tsconfig.json"]
        .iter()
        .any(|name| dir.join(name).exists());
    if !has_config {
        let config = json!({ "compilerOptions": crate::project::language_options() });
        write(&dir.join("jsconfig.json"), &format!("{config:#}\n"))?;
    }
    Ok(())
}

fn write(path: &Path, contents: &str) -> io::Result<()> {
    std::fs::write(path, contents)
        .map_err(|e| io::Error::new(e.kind(), format!("cannot write {}: {e}", path.display())))?;
    eprintln!("wrote {}", path.display());
    Ok(())
}
