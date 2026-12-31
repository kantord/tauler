//! Runs the built binary on layout files and reads what it prints.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

/// A line TypeScript rejects anywhere: the hook is called `useJSONStream`.
const MISTAKE: &str = "useJsonStream(\"x\");\n";

fn dir_with(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

struct Outcome {
    success: bool,
    stdout: String,
    stderr: String,
}

impl Outcome {
    /// The diagnostics, one per line of output that starts one.
    fn errors(&self) -> Vec<&str> {
        self.stdout
            .lines()
            .filter(|line| line.contains(": error TS"))
            .collect()
    }

    /// Fails unless the run reported exactly one error per entry, each at a place
    /// written the way tsc does: `layout.jsx(3,7)`.
    #[track_caller]
    fn assert_errors_at(&self, places: &[&str]) {
        assert!(!self.success, "expected a nonzero exit code\n{self}");
        for place in places {
            assert!(
                self.errors()
                    .iter()
                    .any(|e| e.contains(&format!("{place}: error TS"))),
                "expected an error at {place}\n{self}"
            );
        }
        assert_eq!(self.errors().len(), places.len(), "{self}");
    }
}

impl std::fmt::Display for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "success: {}\nstdout:\n{}\nstderr:\n{}",
            self.success, self.stdout, self.stderr
        )
    }
}

fn run_with_home(home: &Path, args: &[&Path]) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_tauler-type-check"))
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_CACHE_HOME")
        .output()
        .unwrap();
    Outcome {
        success: output.status.success(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

fn run(args: &[&Path]) -> Outcome {
    run_with_home(tempfile::tempdir().unwrap().path(), args)
}

/// Every file below `dir`.
fn files_below(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_below(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    files_below(dir)
        .into_iter()
        .map(|path| (path.clone(), fs::read(path).unwrap()))
        .collect()
}

#[test]
fn reports_mistakes_where_the_author_wrote_them() {
    let dir = dir_with(&[(
        "layout.op.mdx",
        r#"---
theme:
  mode: dark
---
import { Progress } from "@ui/progress";

const data = useJsonStream("x");

export default function render() {
  return (
    <root>
      <div className="flex">{data}</div>
      <Progress />
    </root>
  );
}
"#,
    )]);

    run(&[&dir.path().join("layout.op.mdx")]).assert_errors_at(&[
        "layout.op.mdx(7,14)",
        "layout.op.mdx(12,12)",
        "layout.op.mdx(13,8)",
    ]);
}

#[test]
fn unterminated_frontmatter_is_an_error_at_the_file() {
    let dir = dir_with(&[("layout.op.mdx", "---\ntheme:\n  mode: dark\n")]);

    let outcome = run(&[dir.path()]);

    assert!(!outcome.success, "{outcome}");
    assert!(
        outcome
            .stdout
            .lines()
            .any(|line| line.contains("layout.op.mdx") && line.contains("frontmatter")),
        "{outcome}"
    );
}

#[test]
fn a_directory_stands_for_its_op_mdx_layout_before_its_jsx_one() {
    let both = dir_with(&[("layout.op.mdx", MISTAKE), ("layout.jsx", MISTAKE)]);
    let jsx_only = dir_with(&[("layout.jsx", MISTAKE)]);

    run(&[both.path()]).assert_errors_at(&["layout.op.mdx(1,1)"]);
    run(&[jsx_only.path()]).assert_errors_at(&["layout.jsx(1,1)"]);
}

#[test]
fn without_a_path_checks_the_layout_in_the_home_directory() {
    let home = dir_with(&[(".config/tauler/layout.op.mdx", MISTAKE)]);

    run_with_home(home.path(), &[]).assert_errors_at(&["layout.op.mdx(1,1)"]);
}

#[test]
fn a_missing_layout_fails_and_names_the_path_looked_at() {
    let dir = dir_with(&[]);

    let outcome = run(&[dir.path()]);

    assert!(!outcome.success, "{outcome}");
    assert!(
        outcome.stderr.contains(dir.path().to_str().unwrap()),
        "{outcome}"
    );
}

#[test]
fn checking_writes_nothing() {
    let home = dir_with(&[(
        ".config/tauler/layout.jsx",
        &format!("import * as d3 from \"d3\";\n{MISTAKE}"),
    )]);
    let before = contents(home.path());

    run_with_home(home.path(), &[]).assert_errors_at(&["layout.jsx(2,1)"]);

    assert_eq!(contents(home.path()), before);
}

#[test]
fn reports_mistakes_in_an_imported_jsx_file() {
    let dir = dir_with(&[
        (
            "layout.jsx",
            "import Clock from \"./Clock.jsx\";\nClock();\n",
        ),
        (
            "Clock.jsx",
            "export default function Clock() {\n  return <div className=\"flex\" />;\n}\n",
        ),
    ]);

    run(&[dir.path()]).assert_errors_at(&["Clock.jsx(2,15)"]);
}

#[test]
fn reports_mistakes_in_a_js_helper_only_when_it_asks_for_checking() {
    let mistake = "export const n = Math.flor(1);\n";
    let dir = dir_with(&[
        (
            "layout.jsx",
            "import { n } from \"./plain.js\";\nimport { n as m } from \"./checked.js\";\nwarn(`${n} ${m}`);\n",
        ),
        ("plain.js", mistake),
        ("checked.js", &format!("// @ts-check\n{mistake}")),
    ]);

    run(&[dir.path()]).assert_errors_at(&["checked.js(2,23)"]);
}

#[test]
fn what_a_js_helper_exports_is_typed_in_the_layout() {
    let dir = dir_with(&[
        (
            "layout.jsx",
            "import { label } from \"./label.js\";\nlabel().toFixed(1);\n",
        ),
        (
            "label.js",
            "export function label() {\n  return \"cpu\";\n}\n",
        ),
    ]);

    run(&[dir.path()]).assert_errors_at(&["layout.jsx(2,9)"]);
}

#[test]
fn write_types_gives_an_editor_the_definitions_instead_of_checking() {
    let dir = dir_with(&[("layout.jsx", MISTAKE)]);

    let outcome = run(&[Path::new("--write-types"), dir.path()]);

    assert!(outcome.success, "{outcome}");
    assert_eq!(outcome.errors(), Vec::<&str>::new());
    assert_eq!(
        fs::read_to_string(dir.path().join("tauler.d.ts")).expect("tauler.d.ts is written"),
        tauler_core::typescript::definitions()
    );
    let jsconfig =
        fs::read_to_string(dir.path().join("jsconfig.json")).expect("jsconfig.json is written");
    let jsconfig: serde_json::Value = serde_json::from_str(&jsconfig).unwrap();
    assert!(jsconfig["compilerOptions"]["jsx"].is_string(), "{jsconfig}");
}

#[test]
fn write_types_leaves_an_existing_editor_config_alone() {
    for config in ["jsconfig.json", "tsconfig.json"] {
        let dir = dir_with(&[("layout.jsx", ""), (config, "{ /* mine */ }")]);

        let outcome = run(&[Path::new("--write-types"), dir.path()]);

        assert!(outcome.success, "{outcome}");
        let names: Vec<PathBuf> = files_below(dir.path())
            .iter()
            .map(|path| path.strip_prefix(dir.path()).unwrap().to_owned())
            .collect();
        let mut expected = [config, "layout.jsx", "tauler.d.ts"].map(PathBuf::from);
        expected.sort();
        assert_eq!(names, expected);
        assert_eq!(
            fs::read_to_string(dir.path().join(config)).unwrap(),
            "{ /* mine */ }"
        );
    }
}

/// Copies each layout of the repository, with the files around it, to `to`, so that
/// nothing is written into the checkout. Returns the copied layout files.
fn copy_repository_layouts(to: &Path) -> Vec<PathBuf> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut layouts = Vec::new();
    for root in ["examples", "tauler-e2e/fixtures", "taulerbox/fixtures"] {
        for path in files_below(&repo.join(root)) {
            let relative = path.strip_prefix(repo).unwrap();
            // Generated and gitignored: present on some machines only.
            if relative.components().any(|c| c.as_os_str() == ".data") {
                continue;
            }
            let copy = to.join(relative);
            fs::create_dir_all(copy.parent().unwrap()).unwrap();
            fs::copy(&path, &copy).unwrap();
            if path.ends_with("layout.op.mdx") || path.ends_with("layout.jsx") {
                layouts.push(copy);
            }
        }
    }

    for generated in [
        "examples/d3-charts/.data/crates.js",
        "examples/weather-map/.data/__CITY__.js",
    ] {
        let path = to.join(generated);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            "/** @type {any} */\nconst data = {};\nexport default data;\n",
        )
        .unwrap();
    }
    // A template: `examples/weather_map_tracer.rs` fills in the look.
    let weather = to.join("examples/weather-map/layout.jsx");
    let template = fs::read_to_string(&weather).unwrap();
    fs::write(&weather, template.replace("__LOOK__", "planet")).unwrap();

    layouts
}

#[test]
fn every_layout_in_this_repository_type_checks() {
    let dir = tempfile::tempdir().unwrap();
    let layouts = copy_repository_layouts(dir.path());
    assert!(layouts.len() >= 10, "found only {layouts:?}");
    let args: Vec<&Path> = layouts.iter().map(PathBuf::as_path).collect();

    let outcome = run(&args);
    assert!(outcome.success, "{outcome}");
    assert_eq!(outcome.errors(), Vec::<&str>::new());

    // Silence only means something if each of them was really checked.
    let mut places = Vec::new();
    for layout in &layouts {
        let text = fs::read_to_string(layout).unwrap();
        let text = format!("{}\n{MISTAKE}", text.trim_end());
        fs::write(layout, &text).unwrap();
        let relative = layout.strip_prefix(dir.path()).unwrap();
        places.push(format!(
            "{}({},1)",
            relative.display(),
            text.lines().count()
        ));
    }
    let places: Vec<&str> = places.iter().map(String::as_str).collect();
    run(&args).assert_errors_at(&places);
}
