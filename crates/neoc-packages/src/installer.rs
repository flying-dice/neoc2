//! How a host other than `neoc` runs `neoc install`: as the program `neoc-install`, next to its own, so that it does not
//! need the code for downloads. `neoc` has the installer built in.

use std::{convert::Infallible, env, ffi::OsString, io, process::Command};

const PROGRAM: &str = "neoc-install";

/// Before the names of the aliases that the host has itself, separated by commas. An empty text means none. It is only
/// taken as the first argument, so a user cannot give it through a host.
pub const RESERVED_ALIASES: &str = "--reserved-aliases";

/// Before the names of what the host has for native modules, separated by commas. An empty text means none. It is only
/// taken right after [`RESERVED_ALIASES`] and its names. Without it, the installer takes all that it knows.
pub const NATIVE_CAPABILITIES: &str = "--native-capabilities";

/// The aliases that packages cannot have in `neoc`: `@neoc` is kept for its own, such as `@neoc/stdio` in `--allow`.
pub const NEOC_ALIASES: &str = "neoc";

/// Runs the installer with the arguments of the user, for a host that has these aliases and
/// this for native modules, and ends this process with it.
/// On Unix the installer takes the place of this process, so that there is one program to stop, with one status. On
/// Windows this process waits for it, and ends with its status. Comes back only if the installer cannot start.
pub fn run(
    arguments: impl IntoIterator<Item = OsString>,
    reserved_aliases: &str,
    native_capabilities: &str,
) -> io::Result<Infallible> {
    // The program of the host can be a link to where both are.
    let program = env::current_exe()?.canonicalize()?.with_file_name(PROGRAM);
    let program = program.with_extension(env::consts::EXE_EXTENSION);
    let mut command = Command::new(&program);
    command
        .args([RESERVED_ALIASES, reserved_aliases])
        .args([NATIVE_CAPABILITIES, native_capabilities])
        .args(arguments);
    let error = hand_over_to(command);
    let problem = format!("{}: {error}", program.display());
    Err(io::Error::new(error.kind(), problem))
}

#[cfg(unix)]
fn hand_over_to(mut command: Command) -> io::Error {
    std::os::unix::process::CommandExt::exec(&mut command)
}

#[cfg(windows)]
fn hand_over_to(mut command: Command) -> io::Error {
    match command.status() {
        // On Windows, a program that has ended always has a code.
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => error,
    }
}
