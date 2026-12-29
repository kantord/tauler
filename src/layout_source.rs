//! Which files a bar's layout is made of, and how to load them into a
//! [`crate::config::TaulerConfig`] plus a JS source string ready for
//! [`crate::jsx::JsxEvaluator`].
//!
//! Two coexisting formats, chosen once at startup and never re-detected — see
//! `docs/adr/0036-the-layout-files-config-moves-into-its-own-frontmatter.md`
//! for the full rationale:
//!
//! - `layout.op.mdx`: a single file, YAML frontmatter for `theme`/`fonts`/`memory` above a JSX
//!   body. tauler does its own plain-text frontmatter split (see [`split_frontmatter`])
//!   and passes the body through unchanged, below as many blank lines as the frontmatter
//!   took ([`LoadedLayout::js_source`]) — there is no markdown/mdx lowering step. Layout
//!   files use an imperative `export default function render() {...}` convention, and real
//!   mdx lowering (e.g. `optative_script_mdx::lower::lower_to_tsx_with_frontmatter`)
//!   synthesizes its own `export default`, which collides with that convention. This is a
//!   deliberate, documented choice, not a missing feature — see `docs/adr/0036`.
//! - the legacy pair: `layout.jsx` (raw JSX, used verbatim) plus a sibling
//!   `config.yaml` (parsed by [`crate::config::TaulerConfig::from_yaml`]).

use crate::config::TaulerConfig;

/// Which files a bar's layout is made of — the new layout.op.mdx path, or the legacy
/// layout.jsx + config.yaml pair. See docs/adr/0036.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutSource {
    Mdx(std::path::PathBuf),
    Legacy {
        layout: std::path::PathBuf,
        config: std::path::PathBuf,
    },
}

impl LayoutSource {
    /// `layout.op.mdx` in `config_dir` if it exists, else the legacy pair if `layout.jsx`
    /// exists, else `None` (nothing configured at all). Checked once; never re-detected.
    pub fn detect(config_dir: &std::path::Path) -> Option<Self> {
        let mdx_path = config_dir.join("layout.op.mdx");
        if mdx_path.exists() {
            return Some(Self::Mdx(mdx_path));
        }
        let layout_path = config_dir.join("layout.jsx");
        if layout_path.exists() {
            return Some(Self::Legacy {
                layout: layout_path,
                config: config_dir.join("config.yaml"),
            });
        }
        None
    }

    /// The directory this source's own file(s) live in — where a sibling
    /// Lockfile belongs (`docs/adr/0041`'s "the Lockfile sits next to the layout
    /// file, wherever that is," not a hardcoded config-dir constant).
    pub fn dir(&self) -> &std::path::Path {
        let path = self.path();
        path.parent().unwrap_or(path)
    }

    /// The file holding the layout's JSX — what that file's `import.meta` reports.
    pub fn path(&self) -> &std::path::Path {
        match self {
            Self::Mdx(path) => path,
            Self::Legacy { layout, .. } => layout,
        }
    }
}

/// Why loading a `LayoutSource` failed.
#[derive(Debug)]
pub enum LayoutLoadError {
    Read {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    /// Opened a `---` frontmatter fence but never found a closing one.
    Frontmatter { path: std::path::PathBuf },
    Config {
        path: std::path::PathBuf,
        source: serde_yaml::Error,
    },
}

impl std::fmt::Display for LayoutLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read { path, source } => {
                write!(f, "cannot read layout file {}: {source}", path.display())
            }
            Self::Frontmatter { path } => {
                write!(
                    f,
                    "unterminated frontmatter block in layout file {}: opened with `---` but no closing `---` line was found",
                    path.display()
                )
            }
            Self::Config { path, source } => {
                write!(f, "invalid config YAML in {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for LayoutLoadError {}

#[derive(Debug)]
pub struct LoadedLayout {
    pub config: TaulerConfig,
    /// The JS body, each line at the number it has in the layout file: a frontmatter is
    /// replaced by as many blank lines, so an error names the line the author sees.
    pub js_source: String,
}

/// Outcome of [`split_frontmatter`]: whether `source` opened with a YAML frontmatter
/// block, and what's on each side of it.
#[derive(Debug, PartialEq)]
enum FrontmatterSplit<'a> {
    /// `source` does not open with a `---` line: there is no frontmatter at all, and the
    /// entire input is the body (the caller already holds `source` for that; this variant
    /// carries nothing further).
    NoFrontmatter,
    /// A closed `---`...`---` block was found. `frontmatter` is the raw lines between the
    /// fences, trailing newline kept and not trimmed; `body` is everything after the
    /// closing fence's line, unchanged.
    Frontmatter { frontmatter: &'a str, body: &'a str },
    /// `source` opens with a `---` line but no later line is exactly `---`: a typo'd or
    /// missing closing fence. Kept distinct from `NoFrontmatter` so a broken fence doesn't
    /// silently vanish into "no config".
    UnterminatedFrontmatter,
}

/// Splits a leading YAML frontmatter block off `source`, if present — a line that is
/// exactly `---`, then arbitrary lines, then another line that is exactly `---`. Plain
/// text search, not markdown parsing (tauler's layout body is never markdown — see
/// docs/adr/0036's revision).
fn split_frontmatter(source: &str) -> FrontmatterSplit<'_> {
    let (first_line, rest_start) = match source.find('\n') {
        Some(newline) => (&source[..newline], newline + 1),
        None => (source, source.len()),
    };
    if first_line != "---" {
        return FrontmatterSplit::NoFrontmatter;
    }

    let rest = &source[rest_start..];
    let mut search_pos = 0;
    loop {
        let remaining = &rest[search_pos..];
        match remaining.find('\n') {
            Some(newline) => {
                let line = &remaining[..newline];
                if line == "---" {
                    let frontmatter = &rest[..search_pos];
                    let body = &rest[search_pos + newline + 1..];
                    return FrontmatterSplit::Frontmatter { frontmatter, body };
                }
                search_pos += newline + 1;
            }
            None => {
                if remaining == "---" {
                    let frontmatter = &rest[..search_pos];
                    return FrontmatterSplit::Frontmatter {
                        frontmatter,
                        body: "",
                    };
                }
                return FrontmatterSplit::UnterminatedFrontmatter;
            }
        }
    }
}

/// Why the text of a `layout.op.mdx` could not be split into config and body.
#[derive(Debug)]
pub enum SourceError {
    /// Opened with `---` but never closed.
    UnterminatedFrontmatter,
    /// The frontmatter is not valid config YAML.
    Config(serde_yaml::Error),
}

/// The text of a `layout.op.mdx`, split into its config and its JS body: the same split
/// [`load`] makes for the bar, offered on a string so a tool that already holds the file's
/// contents (tauler-screenshot) evaluates exactly the source tauler would, instead of handing
/// the frontmatter fence to the JS engine.
pub fn parse_source(raw: &str) -> Result<LoadedLayout, SourceError> {
    match split_frontmatter(raw) {
        FrontmatterSplit::NoFrontmatter => Ok(LoadedLayout {
            config: TaulerConfig::default(),
            js_source: raw.to_string(),
        }),
        FrontmatterSplit::Frontmatter { frontmatter, body } => {
            let config = TaulerConfig::from_yaml(frontmatter).map_err(SourceError::Config)?;
            let frontmatter_lines = raw[..raw.len() - body.len()].matches('\n').count();
            Ok(LoadedLayout {
                config,
                js_source: "\n".repeat(frontmatter_lines) + body,
            })
        }
        FrontmatterSplit::UnterminatedFrontmatter => Err(SourceError::UnterminatedFrontmatter),
    }
}

/// Loads the config and the JS source to feed into `JsxEvaluator`, from whichever format
/// `source` names.
pub fn load(source: &LayoutSource) -> Result<LoadedLayout, LayoutLoadError> {
    match source {
        LayoutSource::Mdx(path) => {
            let raw = std::fs::read_to_string(path).map_err(|source| LayoutLoadError::Read {
                path: path.clone(),
                source,
            })?;
            parse_source(&raw).map_err(|e| match e {
                SourceError::UnterminatedFrontmatter => {
                    LayoutLoadError::Frontmatter { path: path.clone() }
                }
                SourceError::Config(source) => LayoutLoadError::Config {
                    path: path.clone(),
                    source,
                },
            })
        }
        LayoutSource::Legacy { layout, config } => {
            let js_source =
                std::fs::read_to_string(layout).map_err(|source| LayoutLoadError::Read {
                    path: layout.clone(),
                    source,
                })?;
            let config = if config.exists() {
                let yaml_text =
                    std::fs::read_to_string(config).map_err(|source| LayoutLoadError::Read {
                        path: config.clone(),
                        source,
                    })?;
                TaulerConfig::from_yaml(&yaml_text).map_err(|source| LayoutLoadError::Config {
                    path: config.clone(),
                    source,
                })?
            } else {
                TaulerConfig::default()
            };
            Ok(LoadedLayout { config, js_source })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeMode;

    fn write(dir: &std::path::Path, name: &str, contents: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, contents).expect("write fixture file");
        path
    }

    #[test]
    fn detect_returns_mdx_when_only_layout_op_mdx_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mdx_path = write(dir.path(), "layout.op.mdx", "<Panel />\n");

        let detected = LayoutSource::detect(dir.path());

        assert_eq!(detected, Some(LayoutSource::Mdx(mdx_path)));
    }

    #[test]
    fn dir_returns_the_directory_the_mdx_file_lives_in() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path(), "layout.op.mdx", "<Panel />\n");

        let source = LayoutSource::detect(dir.path()).expect("should detect mdx");

        assert_eq!(source.dir(), dir.path());
    }

    #[test]
    fn dir_returns_the_directory_the_legacy_layout_file_lives_in() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path(), "layout.jsx", "<Panel />\n");

        let source = LayoutSource::detect(dir.path()).expect("should detect legacy");

        assert_eq!(source.dir(), dir.path());
    }

    #[test]
    fn detect_returns_legacy_when_only_layout_jsx_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout_path = write(dir.path(), "layout.jsx", "<Panel />\n");

        let detected = LayoutSource::detect(dir.path());

        assert_eq!(
            detected,
            Some(LayoutSource::Legacy {
                layout: layout_path,
                config: dir.path().join("config.yaml"),
            })
        );
    }

    #[test]
    fn detect_prefers_mdx_when_both_exist() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mdx_path = write(dir.path(), "layout.op.mdx", "<Panel />\n");
        write(dir.path(), "layout.jsx", "<Panel />\n");

        let detected = LayoutSource::detect(dir.path());

        assert_eq!(detected, Some(LayoutSource::Mdx(mdx_path)));
    }

    #[test]
    fn detect_returns_none_when_neither_exists() {
        let dir = tempfile::tempdir().expect("tempdir");

        let detected = LayoutSource::detect(dir.path());

        assert_eq!(detected, None);
    }

    #[test]
    fn load_mdx_with_frontmatter_parses_theme_and_keeps_jsx_body() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mdx_path = write(
            dir.path(),
            "layout.op.mdx",
            "---\ntheme:\n  mode: light\n---\nimport { h } from 'esto'\n\n<Panel id=\"sidebar\" />\n",
        );

        let loaded = load(&LayoutSource::Mdx(mdx_path)).expect("valid mdx should load");

        assert_eq!(loaded.config.theme.mode, Some(ThemeMode::Light));
        assert!(
            loaded.js_source.contains(r#"<Panel id="sidebar" />"#),
            "expected the JSX body to survive lowering, got: {}",
            loaded.js_source
        );
    }

    #[test]
    fn load_mdx_without_frontmatter_defaults_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mdx_path = write(
            dir.path(),
            "layout.op.mdx",
            "import { h } from 'esto'\n\n<Panel id=\"sidebar\" />\n",
        );

        let loaded =
            load(&LayoutSource::Mdx(mdx_path)).expect("mdx without frontmatter should load");

        assert_eq!(loaded.config.theme.mode, None);
    }

    #[test]
    fn load_mdx_with_invalid_frontmatter_yaml_is_a_config_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mdx_path = write(
            dir.path(),
            "layout.op.mdx",
            "---\ntheme: [\n---\n<Panel />\n",
        );

        let err =
            load(&LayoutSource::Mdx(mdx_path)).expect_err("invalid frontmatter YAML must error");

        assert!(
            matches!(err, LayoutLoadError::Config { .. }),
            "expected LayoutLoadError::Config, got: {err:?}"
        );
    }

    #[test]
    fn load_mdx_with_unterminated_frontmatter_is_a_frontmatter_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mdx_path = write(
            dir.path(),
            "layout.op.mdx",
            "---\ntheme:\n  mode: dark\n<Panel />\n",
        );

        let err =
            load(&LayoutSource::Mdx(mdx_path)).expect_err("unterminated frontmatter must error");

        assert!(
            matches!(err, LayoutLoadError::Frontmatter { .. }),
            "expected LayoutLoadError::Frontmatter, got: {err:?}"
        );
    }

    #[test]
    fn load_legacy_reads_config_yaml_and_uses_layout_jsx_verbatim() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout_path = write(dir.path(), "layout.jsx", "<Panel id=\"sidebar\" />\n");
        let config_path = write(dir.path(), "config.yaml", "theme:\n  mode: light\n");

        let loaded = load(&LayoutSource::Legacy {
            layout: layout_path,
            config: config_path,
        })
        .expect("valid legacy pair should load");

        assert_eq!(loaded.config.theme.mode, Some(ThemeMode::Light));
        assert_eq!(loaded.js_source, "<Panel id=\"sidebar\" />\n");
    }

    #[test]
    fn load_legacy_missing_config_yaml_defaults_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout_path = write(dir.path(), "layout.jsx", "<Panel />\n");
        let config_path = dir.path().join("config.yaml"); // deliberately not written

        let loaded = load(&LayoutSource::Legacy {
            layout: layout_path,
            config: config_path,
        })
        .expect("missing config.yaml is not an error");

        assert_eq!(loaded.config.theme.mode, None);
    }

    #[test]
    fn load_legacy_invalid_config_yaml_is_a_config_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout_path = write(dir.path(), "layout.jsx", "<Panel />\n");
        let config_path = write(dir.path(), "config.yaml", "theme: [\n");

        let err = load(&LayoutSource::Legacy {
            layout: layout_path,
            config: config_path,
        })
        .expect_err("invalid config.yaml must error, not silently default");

        assert!(
            matches!(err, LayoutLoadError::Config { .. }),
            "expected LayoutLoadError::Config, got: {err:?}"
        );
    }

    #[test]
    fn split_frontmatter_no_leading_fence_returns_no_frontmatter() {
        let source = "import { h } from 'esto'\n\n<Panel />\n";

        assert_eq!(split_frontmatter(source), FrontmatterSplit::NoFrontmatter);
    }

    #[test]
    fn split_frontmatter_well_formed_block_splits_frontmatter_and_body() {
        let source = "---\ntheme:\n  mode: light\n---\n<Panel />\n";

        assert_eq!(
            split_frontmatter(source),
            FrontmatterSplit::Frontmatter {
                frontmatter: "theme:\n  mode: light\n",
                body: "<Panel />\n",
            }
        );
    }

    #[test]
    fn split_frontmatter_unterminated_block_is_distinct_from_no_frontmatter() {
        // Opens with `---` but never closes: a typo'd closing fence must not silently
        // read as "no frontmatter at all" (which would swallow the whole block, YAML
        // and all, into the JS body).
        let source = "---\ntheme:\n  mode: light\n";

        assert_eq!(
            split_frontmatter(source),
            FrontmatterSplit::UnterminatedFrontmatter
        );
        assert_ne!(
            split_frontmatter(source),
            FrontmatterSplit::NoFrontmatter,
            "an unterminated fence must not be treated the same as no frontmatter"
        );
    }

    #[test]
    fn split_frontmatter_only_closes_on_the_first_closing_fence() {
        // A `---` line further down, inside the body, must not be mistaken for the
        // frontmatter's closing fence.
        let source = "---\ntheme:\n  mode: light\n---\n<Panel />\n---\nmore\n";

        assert_eq!(
            split_frontmatter(source),
            FrontmatterSplit::Frontmatter {
                frontmatter: "theme:\n  mode: light\n",
                body: "<Panel />\n---\nmore\n",
            }
        );
    }

    #[test]
    fn split_frontmatter_closing_fence_at_eof_yields_empty_body() {
        let source = "---\ntheme:\n  mode: light\n---\n";

        assert_eq!(
            split_frontmatter(source),
            FrontmatterSplit::Frontmatter {
                frontmatter: "theme:\n  mode: light\n",
                body: "",
            }
        );
    }

    #[test]
    fn load_legacy_missing_layout_jsx_is_a_read_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let layout_path = dir.path().join("layout.jsx"); // deliberately not written
        let config_path = write(dir.path(), "config.yaml", "theme:\n  mode: light\n");

        let err = load(&LayoutSource::Legacy {
            layout: layout_path,
            config: config_path,
        })
        .expect_err("missing layout.jsx must error");

        assert!(
            matches!(err, LayoutLoadError::Read { .. }),
            "expected LayoutLoadError::Read, got: {err:?}"
        );
    }

    #[test]
    fn parse_source_without_frontmatter_is_the_whole_input_and_default_config() {
        let loaded = parse_source("export default () => null;\n").expect("parses");
        assert_eq!(loaded.js_source, "export default () => null;\n");
        assert_eq!(loaded.config.theme.file, None);
    }

    #[test]
    fn parse_source_splits_frontmatter_from_body() {
        let loaded = parse_source("---\ntheme:\n  file: ~/t.yaml\n---\nexport default 1;\n")
            .expect("parses");
        assert_eq!(loaded.config.theme.file.as_deref(), Some("~/t.yaml"));
        assert_eq!(loaded.js_source, "\n\n\n\nexport default 1;\n");
    }

    #[test]
    fn parse_source_rejects_unterminated_frontmatter() {
        let err = parse_source("---\ntheme: {}\nexport default 1;\n").expect_err("must fail");
        assert!(matches!(err, SourceError::UnterminatedFrontmatter));
    }

    #[test]
    fn parse_source_rejects_invalid_frontmatter_yaml() {
        let err =
            parse_source("---\ntheme: [unclosed\n---\nexport default 1;\n").expect_err("must fail");
        assert!(matches!(err, SourceError::Config(_)));
    }

    /// Loads a `layout.op.mdx` whose only mistake is `mistake`: the evaluator's error, and
    /// the line of the file `mistake` is on.
    fn evaluate_mdx_with(mistake: &str) -> (String, usize) {
        let above = "---\ntheme:\n  mode: light\n---\n\
                     import { store } from 'tauler';\nconst above = 1;\n";
        let dir = tempfile::tempdir().expect("tempdir");
        let path = write(
            dir.path(),
            "layout.op.mdx",
            &format!("{above}{mistake}\nexport default () => <div />;\n"),
        );

        let loaded = load(&LayoutSource::Mdx(path.clone())).expect("the file should load");
        let err =
            crate::jsx::JsxEvaluator::new(&loaded.js_source, serde_json::Value::Null, Some(&path))
                .err()
                .expect("the evaluation must fail")
                .to_string();

        (err, above.lines().count() + 1)
    }

    #[test]
    fn a_syntax_error_below_frontmatter_is_reported_at_its_line_in_the_file() {
        let (err, line) = evaluate_mdx_with("const = 1;");

        assert!(
            err.contains(&format!("layout.op.mdx:{line}:")),
            "expected line {line}, got: {err}"
        );
    }

    #[test]
    fn a_runtime_error_below_frontmatter_is_reported_at_its_line_in_the_file() {
        let (err, line) = evaluate_mdx_with("throw new Error('boom');");

        assert!(
            err.contains("boom") && err.contains(&format!("layout.jsx:{line}:")),
            "expected line {line}, got: {err}"
        );
    }

    #[test]
    fn a_refused_store_below_frontmatter_is_reported_at_its_line_in_the_file() {
        let (err, line) = evaluate_mdx_with("let a = store({});");

        assert!(
            err.contains(&format!("layout.op.mdx:{line}: store()")),
            "expected line {line}, got: {err}"
        );
    }
}
