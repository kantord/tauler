//! Type-checks a layout file and everything it imports, or writes the files an editor needs
//! to do so.
//!
//! The checker is [tsrs](https://github.com/oxc-project/tsrs), a Rust port of the TypeScript
//! compiler, linked in so that nothing has to be installed. It is given a project that exists
//! only in memory ([`project`]): a tsconfig naming the layout files, and tauler's own type
//! definitions. Checking therefore writes nothing to disk.
//!
//! TypeScript reads a `layout.op.mdx` through a content mapper, a child process that turns
//! the file into JavaScript and says where each part came from. That process is this same
//! binary, started in a hidden mode ([`content_mapper`]).
//!
//! JSX files are always checked. A `.js` helper is checked only if it has a `// @ts-check`
//! comment, but what it exports is typed either way ([`report`]).

mod check;
mod content_mapper;
mod editor;
mod layout;
mod project;
mod report;

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Type-check tauler layout files.
#[derive(Parser)]
#[command(version, args_conflicts_with_subcommands = true)]
struct Cli {
    /// Layout files, or directories holding one [default: ~/.config/tauler]
    paths: Vec<PathBuf>,
    /// Instead of checking, write tauler.d.ts next to each layout file, and a jsconfig.json
    /// unless there is an editor config already
    #[arg(long)]
    write_types: bool,
    #[command(subcommand)]
    mode: Option<Mode>,
}

#[derive(Subcommand)]
enum Mode {
    #[command(hide = true)]
    ContentMapper,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("tauler-type-check: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode, Box<dyn Error>> {
    if let Some(Mode::ContentMapper) = cli.mode {
        content_mapper::serve()?;
        return Ok(ExitCode::SUCCESS);
    }

    let layouts = layout::find_all(cli.paths)?;
    if cli.write_types {
        for layout in &layouts {
            editor::write_types(layout)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    Ok(if check::check(&layouts)? {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
