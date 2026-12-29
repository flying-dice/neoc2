use std::{
    env,
    ffi::OsString,
    process::{Command, ExitCode},
};

use crate::Outcome;

const PROGRAM: &str = "neoc-install";

/// Runs `neoc install` with the arguments after it. It is a program of its own, next to this one, so that scripts start
/// without loading it.
pub fn run(arguments: impl Iterator<Item = OsString>, aliases: Option<&str>) -> Outcome<ExitCode> {
    // `neoc` can be a link to where both are.
    let program = env::current_exe()?.canonicalize()?.with_file_name(PROGRAM);
    let program = program.with_extension(env::consts::EXE_EXTENSION);
    let mut command = Command::new(&program);
    if let Some(names) = aliases {
        command.env(neoc_packages::HOST_ALIASES, names);
    } else {
        command.env_remove(neoc_packages::HOST_ALIASES);
    }
    let status = command.args(arguments).status();
    let status = status.map_err(|error| format!("{}: {error}", program.display()))?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
