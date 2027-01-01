//! `neoc eval` runs code from the command line.

use std::{ffi::OsString, iter, path::Path, process::ExitCode};

use neoc_disk::StartDirectory;

use crate::{
    Outcome, Script,
    arguments::Arguments,
    code::has_code,
    errors,
    permissions::{self, Grants},
    run_script, run_with_enough_stack, tell,
};

pub const COMMAND: &str = "eval";

const USAGE: &str = "\
usage: neoc eval [--no-native] [--allow MODULE,...] [-A] [--no-prompt] [--] CODE [ARGUMENT...]
       neoc eval -h | --help | -V | --version";

const HELP: &str = "\
Runs CODE as a script in the current folder, where `require` starts. What it does not print is not shown.
The code gets `(eval)` and each ARGUMENT as `...`, and errors call it `(eval)` too.

The flags come before CODE, and are those of `neoc FILE`. `neoc --help` lists them.
Use -- before CODE if it starts with a dash, including a comment.
CODE belongs to no project: neither a `neoc.json` nor an earlier answer `always` counts for it.

The status is 0 if nothing failed, and 1 for any error that nothing catches, also in a task.
CODE can end with a status of its own.";

/// Stands for the file that the code is not in.
const NAME: &str = "(eval)";

/// `arguments` are those behind the command.
pub fn run(arguments: impl Iterator<Item = OsString>) -> Outcome<ExitCode> {
    let with_usage = |problem: &str| format!("{problem}\n{USAGE}");
    let arguments = Arguments::of_eval(arguments).map_err(|problem| with_usage(&problem))?;
    if let Some(about) = &arguments.about {
        tell(about, &format!("{USAGE}\n\n{HELP}"));
        return Ok(ExitCode::SUCCESS);
    }
    let code = arguments.of_script.split_first();
    let (code, of_code) = code.ok_or_else(|| with_usage("no CODE is named"))?;
    let source = code.as_encoded_bytes();
    // Such as a variable of a shell that is not set.
    if !has_code(source) {
        return Err(with_usage("there is nothing to run in CODE").into());
    }
    let of_code: Vec<_> = iter::once(NAME.into())
        .chain(of_code.iter().cloned())
        .collect();
    run_with_enough_stack(|| {
        let start_directory = StartDirectory::of_process();
        let in_environment = permissions::allowed_in_environment();
        let permissions = Grants::new(&arguments, in_environment, &start_directory, None)?;
        let script = Script {
            file: Path::new(NAME),
            source,
            arguments: &of_code,
        };
        let wants_native_code = arguments.wants_native_code;
        // Count every reported error, including failures in earlier tasks.
        let _ = run_script(&script, start_directory, permissions, wants_native_code)?;
        Ok(if errors::were_told() {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        })
    })
}
