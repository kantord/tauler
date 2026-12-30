//! Runs the checker over the project of [`crate::project`].

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tsrs_ast::Diagnostic;
use tsrs_core::context::Context;
use tsrs_core::P;
use tsrs_execute::sys::{new_system, OsSys};
use tsrs_execute::tsc::{ExitStatus, ReadWriteCloser, System};
use tsrs_vfs::FS;

use crate::{project, report};

/// Checking recurses deeply; this is the stack tsrs gives its own command thread.
const STACK_SIZE: usize = 512 << 20;

/// Prints what is wrong with `layouts` and returns whether nothing is.
pub fn check(layouts: &[PathBuf]) -> io::Result<bool> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn_scoped(scope, || run_checker(layouts))?
            .join()
            .map_err(|_| io::Error::other("the type checker crashed"))?
    })
}

fn run_checker(layouts: &[PathBuf]) -> io::Result<bool> {
    let system: &'static LayoutSystem = Box::leak(Box::new(LayoutSystem::new(layouts)));
    let args = ["--runExternalCode", "--project", project::TSCONFIG].map(String::from);
    let result = tsrs_execute::execute::command_line(&Context::background(), system, args.to_vec());
    system.flush();

    let found = system.diagnostics.lock().unwrap();
    if found.is_empty() && result.status != ExitStatus::Success {
        return Err(io::Error::other(
            "the type checker failed without saying why",
        ));
    }
    let wanted: Vec<_> = found
        .iter()
        .copied()
        .filter(|&d| report::is_wanted(d))
        .collect();
    report::print(&wanted, Path::new(system.get_current_directory()))?;
    Ok(wanted.is_empty())
}

/// The operating system as the checker sees it: with our project in its file system, this
/// binary as the content mapper, and its diagnostics collected instead of printed.
struct LayoutSystem {
    os: OsSys,
    fs: Arc<dyn FS>,
    diagnostics: Arc<Mutex<Vec<P<Diagnostic>>>>,
    sink: Box<dyn Fn(P<Diagnostic>) + Send + Sync>,
}

impl LayoutSystem {
    fn new(layouts: &[PathBuf]) -> Self {
        let os = new_system();
        let diagnostics = Arc::new(Mutex::new(Vec::new()));
        Self {
            fs: project::overlay(os.fs(), layouts),
            os,
            diagnostics: Arc::clone(&diagnostics),
            sink: Box::new(move |diagnostic| diagnostics.lock().unwrap().push(diagnostic)),
        }
    }
}

impl System for LayoutSystem {
    fn fs(&self) -> Arc<dyn FS> {
        Arc::clone(&self.fs)
    }

    fn diagnostic_sink(&self) -> Option<&(dyn Fn(P<Diagnostic>) + Sync)> {
        Some(&self.sink)
    }

    fn spawn(
        &self,
        command: &[String],
        _dir: &str,
        stderr: Option<Box<dyn Write + Send>>,
    ) -> Result<ReadWriteCloser, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut command = command.to_vec();
        command[0] = exe.to_string_lossy().into_owned();
        // Not `_dir`: that is the mapper's package, which is not on disk.
        self.os
            .spawn(&command, self.get_current_directory(), stderr)
    }

    fn default_library_path(&self) -> &str {
        self.os.default_library_path()
    }

    fn get_current_directory(&self) -> &str {
        self.os.get_current_directory()
    }

    fn write(&self, text: &str) {
        self.os.write(text);
    }

    fn flush(&self) {
        self.os.flush();
    }

    fn write_output_is_tty(&self) -> bool {
        self.os.write_output_is_tty()
    }

    fn get_environment_variable(&self, name: &str) -> Option<String> {
        self.os.get_environment_variable(name)
    }

    fn now(&self) -> Instant {
        self.os.now()
    }

    fn since_start(&self) -> Duration {
        self.os.since_start()
    }
}
