use std::{
    env,
    error::Error,
    ffi::OsString,
    process::{Command, ExitCode},
};

const PROGRAM: &str = "neoc-install";

/// Runs `neoc install` with the arguments after it. It is a program of its own, next to this one, so that scripts start
/// without loading it.
pub fn run(
    arguments: impl Iterator<Item = OsString>,
) -> Result<ExitCode, Box<dyn Error + Send + Sync>> {
    // `neoc` can be a link to where both are.
    let program = env::current_exe()?.canonicalize()?.with_file_name(PROGRAM);
    let program = program.with_extension(env::consts::EXE_EXTENSION);
    let status = Command::new(&program).args(arguments).status();
    let status = status.map_err(|error| format!("{}: {error}", program.display()))?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
