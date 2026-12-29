//! How a host runs `neoc install`. The installer is a program of its own, next to the one of the host, so that scripts
//! start without loading it.

use std::{
    env,
    ffi::OsString,
    io,
    process::{Command, ExitCode},
};

const PROGRAM: &str = "neoc-install";

/// Before the names of the aliases that the host has itself, separated by commas. An empty text means none. It is only
/// taken as the first argument, so a user cannot give it through a host.
pub const RESERVED_ALIASES: &str = "--reserved-aliases";

/// The aliases that `neoc` has. `@batteries` is not one: `neoc` has them only for Lute's own library.
pub const NEOC_ALIASES: &str = "lute,neoc,rust,std";

/// Runs the installer with the arguments of the user, for a host that has these aliases.
pub fn run(
    arguments: impl IntoIterator<Item = OsString>,
    reserved_aliases: &str,
) -> io::Result<ExitCode> {
    // The program of the host can be a link to where both are.
    let program = env::current_exe()?.canonicalize()?.with_file_name(PROGRAM);
    let program = program.with_extension(env::consts::EXE_EXTENSION);
    let status = Command::new(&program)
        .args([RESERVED_ALIASES, reserved_aliases])
        .args(arguments)
        .status();
    let status = status
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", program.display())))?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
