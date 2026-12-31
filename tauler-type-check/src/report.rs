//! Decides which of the checker's diagnostics to show, and prints them the way tsc does.
//!
//! TypeScript's switch for checking JavaScript covers `.js` and `.jsx` alike. It is on, and
//! what it finds in a `.js` helper that did not ask for checking is dropped here. Hiding it
//! with a `// @ts-nocheck` in front of the helper would move the code to another line.

use std::io::{self, IsTerminal, Write};
use std::path::Path;

use tsrs_ast::{Diagnostic, SourceFile};
use tsrs_compiler::diagnosticwriter::{
    format_diagnostic_with_color_and_context, write_error_summary_text, write_format_diagnostic,
    FormattingOptions,
};
use tsrs_core::tspath::ComparePathsOptions;
use tsrs_core::P;

pub fn is_wanted(diagnostic: P<Diagnostic>) -> bool {
    diagnostic
        .file()
        .is_none_or(|file| asks_for_checking(file) || has_syntax_errors(file))
}

fn asks_for_checking(file: P<SourceFile>) -> bool {
    !file.file_name().ends_with(".js")
        || file
            .check_js_directive()
            .is_some_and(|directive| directive.enabled)
}

/// The checker looks at types only once no file has a syntax error, so whatever it says
/// about such a file is about its syntax.
fn has_syntax_errors(file: P<SourceFile>) -> bool {
    !file.diagnostics().is_empty() || !file.js_diagnostics().is_empty()
}

pub fn print(diagnostics: &[P<Diagnostic>], current_dir: &Path) -> io::Result<()> {
    let options = FormattingOptions {
        new_line: "\n".to_string(),
        compare_paths_options: ComparePathsOptions {
            current_directory: current_dir.to_string_lossy().into_owned(),
            use_case_sensitive_file_names: true,
        },
    };
    let mut stdout = io::stdout().lock();
    let pretty = stdout.is_terminal() && std::env::var_os("NO_COLOR").is_none();

    let mut out = Vec::new();
    for &diagnostic in diagnostics {
        if pretty {
            format_diagnostic_with_color_and_context(&mut out, diagnostic, &options);
            out.push(b'\n');
        } else {
            write_format_diagnostic(&mut out, diagnostic, &options);
        }
    }
    if pretty {
        write_error_summary_text(&mut out, diagnostics, &options);
    }
    stdout.write_all(&out)
}
