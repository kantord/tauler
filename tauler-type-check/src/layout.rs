//! Finds the layout files the command line stands for.

use std::error::Error;
use std::path::{Path, PathBuf};

/// The absolute path of the layout file each of `paths` stands for. No paths at all stand
/// for the directory tauler itself reads.
pub fn find_all(mut paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    if paths.is_empty() {
        let home = std::env::var_os("HOME").ok_or("HOME is not set, so name a layout file")?;
        paths.push(Path::new(&home).join(".config/tauler"));
    }
    paths.iter().map(|path| find(path)).collect()
}

fn find(path: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let path = std::path::absolute(path)?;
    if path.is_file() {
        return Ok(path);
    }
    if !path.is_dir() {
        return Err(format!("{} does not exist", path.display()).into());
    }
    // The order of `LayoutSource::detect` in tauler.
    ["layout.op.mdx", "layout.jsx"]
        .iter()
        .map(|name| path.join(name))
        .find(|file| file.is_file())
        .ok_or_else(|| format!("no layout.op.mdx or layout.jsx in {}", path.display()).into())
}
