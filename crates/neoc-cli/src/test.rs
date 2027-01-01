//! `neoc test` runs files one after the other, each in a VM of its own, and says which failed.

use std::{
    env,
    ffi::{OsStr, OsString},
    fmt::Display,
    fs,
    io::{self, Write},
    iter,
    path::Path,
    process::ExitCode,
    sync::{Mutex, MutexGuard, PoisonError},
};

use luau_vm::flush_output;
use neoc_disk::StartDirectory;

use crate::{
    Outcome, Script,
    arguments::{Arguments, is_flag},
    code::has_code,
    errors,
    permissions::{self, Grants},
    question::visible,
    run_script, run_with_enough_stack, tell,
};

pub const COMMAND: &str = "test";

const USAGE: &str = "\
usage: neoc test [--no-native] [--allow MODULE,...] [-A] [--no-prompt] FILE... [-- ARGUMENT...]
       neoc test -h | --help | -V | --version";

const HELP: &str = "\
Runs each FILE as a script of its own, in this order, and says which passed and which failed.
A file fails with any error that nothing catches, such as that of `assert`, also in a task. The others still run.
A file without any code fails too. So does one that ends neoc, and then no other runs.

Only the files that are named run. A folder is no FILE.
Each gets its name and each ARGUMENT as `...`.

The flags come before the first FILE, and are those of `neoc FILE`. `neoc --help` lists them.

The status is 0 if all passed, and else 1.";

/// The file that runs, as the report shows it.
static RUNNING: Mutex<Option<String>> = Mutex::new(None);

/// What all files have in common.
struct Run<'a> {
    arguments: &'a Arguments,
    /// What each file gets behind its name.
    of_tests: &'a [OsString],
    /// Read once, because a native module of one file could change it for the next.
    in_environment: Vec<String>,
    start_directory: StartDirectory,
}

/// `arguments` are those behind the command.
pub fn run(arguments: impl Iterator<Item = OsString>) -> Outcome<ExitCode> {
    let with_usage = |problem: String| format!("{problem}\n{USAGE}");
    let arguments = Arguments::of_command(arguments).map_err(with_usage)?;
    if let Some(about) = &arguments.about {
        tell(about, &format!("{USAGE}\n\n{HELP}"));
        return Ok(ExitCode::SUCCESS);
    }
    let (files, of_tests) = split(&arguments.of_script).map_err(with_usage)?;
    let in_environment = permissions::allowed_in_environment();
    // Once here, and not as a failure of each file.
    permissions::check(&arguments, &in_environment)?;
    run_with_enough_stack(|| {
        let run = Run {
            arguments: &arguments,
            of_tests,
            in_environment,
            start_directory: StartDirectory::of_process(),
        };
        Ok(run.run_all(files))
    })
}

/// The files, and what is behind the first `--`.
fn split(arguments: &[OsString]) -> Result<(&[OsString], &[OsString]), String> {
    let end = arguments.iter().position(|argument| argument == "--");
    let (files, of_tests) = match end {
        Some(end) => (&arguments[..end], &arguments[end + 1..]),
        None => arguments.split_at(arguments.len()),
    };
    if files.is_empty() {
        return Err("no FILE is named".into());
    }
    if files.iter().any(|file| is_flag(file)) {
        // Without the option, whose value can be a password.
        return Err("an option is behind a FILE. Those of neoc come before the first FILE, and those of the tests behind `--`".into());
    }
    Ok((files, of_tests))
}

impl Run<'_> {
    fn run_all(&self, files: &[OsString]) -> ExitCode {
        let mut failed = 0;
        for file in files {
            let name = visible(&file.to_string_lossy());
            *running() = Some(name.clone());
            let result = self.run_file(file);
            *running() = None;
            let were_told = errors::were_told();
            if let Err(error) = &result {
                let _ = writeln!(io::stderr(), "{name}: {error}");
            }
            let has_failed = were_told || result.is_err();
            failed += usize::from(has_failed);
            report_file(has_failed, &name);
        }
        report(format_args!(
            "{} passed, {failed} failed",
            files.len() - failed
        ));
        if failed == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }

    /// Errors of the script itself are told, and are none here.
    fn run_file(&self, file: &OsStr) -> Outcome {
        self.return_to_start()?;
        let path = Path::new(file);
        // Each system has other words for that, and Windows says that access is denied.
        if path.is_dir() {
            return Err("it is a folder. Name the files in it".into());
        }
        let source = fs::read(path)?;
        if !has_code(&source) {
            return Err("there is no code in it, so it tests nothing".into());
        }
        let permissions = Grants::new(
            self.arguments,
            self.in_environment.clone(),
            &self.start_directory,
            self.start_directory.path_of_script(path).as_deref(),
        )?;
        let arguments: Vec<_> = iter::once(file.to_owned())
            .chain(self.of_tests.iter().cloned())
            .collect();
        let script = Script {
            file: path,
            source: &source,
            arguments: &arguments,
        };
        // Count every reported error, including failures in earlier tasks.
        let _ = run_script(
            &script,
            self.start_directory.clone(),
            permissions,
            self.arguments.wants_native_code,
        )?;
        Ok(())
    }

    /// A native module can have changed the directory, and then the next file would be another one.
    fn return_to_start(&self) -> Outcome {
        let start = self.start_directory.path();
        // Both are empty if the system did not say it at the start either.
        if env::current_dir().unwrap_or_default() != start {
            env::set_current_dir(start)
                .map_err(|error| format!("neoc cannot return to where it has started: {error}"))?;
        }
        Ok(())
    }
}

/// The status for a script that ends the program with this one. In a test, that must not pass for a success of what then does not run.
pub fn status_at_exit(status: i32) -> i32 {
    // Another VM can come here at the same time, so this leaves the name.
    let name = running().clone();
    let Some(name) = name else {
        return status;
    };
    errors::tell(format!(
        "{name}: it ended neoc with status {status}, so no test after that ran"
    ));
    report_file(true, &name);
    1
}

fn report_file(has_failed: bool, name: &str) {
    let result = if has_failed { "failed" } else { "passed" };
    report(format_args!("{result} {name}"));
}

/// Behind what the scripts have printed. Goes on if nobody can read it.
fn report(line: impl Display) {
    flush_output();
    let _ = writeln!(io::stdout(), "{line}");
}

fn running() -> MutexGuard<'static, Option<String>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn only_the_first_dashes_end_the_files() {
        for (line, files, of_tests) in [
            ("a.luau", "a.luau", ""),
            ("a.luau b.luau --", "a.luau b.luau", ""),
            ("a.luau -- -x -- b", "a.luau", "-x -- b"),
        ] {
            let expected = (&words(files)[..], &words(of_tests)[..]);
            assert_eq!(split(&words(line)), Ok(expected), "{line}");
        }
    }

    #[test]
    fn a_selection_without_files_or_with_a_late_flag_is_an_error() {
        for line in ["", "--", "-- a.luau", "a.luau --allow pears", "a.luau -A"] {
            assert!(split(&words(line)).is_err(), "{line}");
        }
    }
}
