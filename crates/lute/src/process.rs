//! The program that runs, and others that it starts. Those that wait for one need tokio around them.

use std::{
    env,
    ffi::OsStr,
    panic::resume_unwind,
    process::{Command, ExitStatus, Stdio},
};

use output::output_of;

use crate::{
    MAX_TEXT_SIZE, environment,
    error::{Error, shown, utf8_path},
    os_text,
};

mod output;

/// The folder that the program runs in. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn current_directory() -> Result<String, Error> {
    utf8_path(&env::current_dir().map_err(Error::CurrentDirectory)?)
}

/// The home folder of the user: what the variables say, or else the system. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn home_directory() -> Result<String, Error> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    if let Some(home) = environment::path_in(&[variable])? {
        return Ok(home);
    }
    utf8_path(&env::home_dir().ok_or(Error::NoHomeDirectory)?)
}

/// The file of the running program. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn executable_path() -> Result<String, Error> {
    utf8_path(&env::current_exe().map_err(Error::ExecutablePath)?)
}

/// How a program ended: its status, or the signal that ended it, then what it wrote to stdout and to stderr.
pub type Finished = (Option<i32>, Option<i32>, Vec<u8>, Vec<u8>);

/// Runs a program, and finishes when that has ended. Others that it has started can go on.
///
/// It runs in `directory`, or else where this program does. `variables` is its whole environment: the name of each, and its value
/// behind it. Of two with one name, the later one counts.
///
/// `stdio` is as in Lute: with `default` this gives what the program writes, with `\r\n` as `\n`,
/// and its stdin is empty.
/// With `inherit` the program has the stdin, stdout and stderr of this one, and with `none` all three
/// lead nowhere.
///
/// As in Lute, the program goes on if nobody waits for this any more. The end of tokio's runtime ends it.
pub async fn run(
    program: &[u8],
    arguments: Vec<&[u8]>,
    directory: Option<&[u8]>,
    variables: Vec<&[u8]>,
    stdio: &str,
) -> Result<Finished, Error> {
    refuse_too_long(&[&[program], &*arguments, directory.as_slice(), &variables])?;
    let mut command = Command::new(os_text::from_bytes(program)?);
    for argument in arguments {
        command.arg(os_text::from_bytes(argument)?);
    }
    finish(command, directory, &variables, stdio).await
}

/// As [`run`], but has a shell run the command: `shell`, or else the one that every such system has.
pub async fn run_in_shell(
    command: &[u8],
    shell: Option<&[u8]>,
    directory: Option<&[u8]>,
    variables: Vec<&[u8]>,
    stdio: &str,
) -> Result<Finished, Error> {
    refuse_too_long(&[
        shell.as_slice(),
        &[command],
        directory.as_slice(),
        &variables,
    ])?;
    let shell = shell.map(os_text::from_bytes).transpose()?;
    let command = with_shell(os_text::from_bytes(command)?, shell);
    finish(command, directory, &variables, stdio).await
}

/// More than any system gives a program: Linux up to 6 MiB, macOS 1 MiB and Windows 64 KiB.
const MAX_SIZE_OF_COMMAND: usize = 8 << 20;

/// Before the texts are copied, because a script can pass one long text many times.
fn refuse_too_long(texts: &[&[&[u8]]]) -> Result<(), Error> {
    let mut sizes = texts
        .iter()
        .copied()
        .flatten()
        // As the system keeps them: with a zero at the end, and with a pointer to each.
        .map(|text| text.len() + 1 + size_of::<usize>());
    let size = sizes.try_fold(0_usize, |size, more| {
        size.checked_add(more)
            .filter(|&size| size <= MAX_SIZE_OF_COMMAND)
    });
    size.map(|_| ()).ok_or(Error::TooLongCommand)
}

#[cfg(not(windows))]
fn with_shell(command: &OsStr, shell: Option<&OsStr>) -> Command {
    let mut shell_command = Command::new(shell.unwrap_or(OsStr::new("/bin/sh")));
    shell_command.arg("-c").arg(command);
    shell_command
}

#[cfg(windows)]
fn with_shell(command: &OsStr, shell: Option<&OsStr>) -> Command {
    use std::{os::windows::process::CommandExt, path::Path};

    let shell = shell.unwrap_or(OsStr::new("cmd.exe"));
    let mut shell_command = Command::new(shell);
    let name = Path::new(shell).file_stem().unwrap_or_default();
    if name.eq_ignore_ascii_case("cmd") {
        // With `/s` it takes away the outer quotes, and reads what is inside as it is.
        let quote = OsStr::new("\"");
        shell_command.args(["/d", "/s", "/c"]);
        shell_command.raw_arg([quote, command, quote].join(OsStr::new("")));
    } else {
        shell_command.arg("-c").arg(command);
    }
    shell_command
}

async fn finish(
    mut command: Command,
    directory: Option<&[u8]>,
    variables: &[&[u8]],
    stdio: &str,
) -> Result<Finished, Error> {
    if let Some(directory) = directory {
        command.current_dir(os_text::from_bytes(directory)?);
    }
    set_variables(&mut command, variables)?;
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true);
    let work = match stdio {
        "default" => tokio::spawn(finish_with_output(command)),
        "inherit" => tokio::spawn(finish_without_output(command, Stdio::inherit)),
        "none" => tokio::spawn(finish_without_output(command, Stdio::null)),
        _ => return Err(Error::UnknownStdio(shown(stdio.as_bytes()))),
    };
    // Nobody cancels it but the runtime at its end, and then nobody waits here either.
    work.await
        .unwrap_or_else(|error| resume_unwind(error.into_panic()))
}

fn set_variables(command: &mut Command, variables: &[&[u8]]) -> Result<(), Error> {
    let (variables, rest) = variables.as_chunks();
    if let [name] = rest {
        return Err(Error::VariableWithoutValue(shown(name)));
    }
    command.env_clear();
    for [name, value] in variables {
        // As in Lute, any name goes to the program as it is.
        command.env(os_text::from_bytes(name)?, os_text::from_bytes(value)?);
    }
    Ok(())
}

async fn finish_without_output(
    mut command: tokio::process::Command,
    kind_of_stdio: fn() -> Stdio,
) -> Result<Finished, Error> {
    command
        .stdin(kind_of_stdio())
        .stdout(kind_of_stdio())
        .stderr(kind_of_stdio());
    let mut program = command.spawn().map_err(Error::Spawning)?;
    let status = program.wait().await.map_err(Error::Waiting)?;
    Ok((status.code(), signal(status), Vec::new(), Vec::new()))
}

/// The program finds nothing in its stdin.
async fn finish_with_output(mut command: tokio::process::Command) -> Result<Finished, Error> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let program = command.spawn().map_err(Error::Spawning)?;
    let (status, output) = output_of(program, MAX_TEXT_SIZE).await?;
    let [stdout, stderr] = output.map(with_unix_lines);
    Ok((status.code(), signal(status), stdout, stderr))
}

/// In place, because the text can be most of the memory that there is.
fn with_unix_lines(mut text: Vec<u8>) -> Vec<u8> {
    text.dedup_by(|byte, before| {
        let is_end = (*before, *byte) == (b'\r', b'\n');
        if is_end {
            *before = b'\n';
        }
        is_end
    });
    text
}

#[cfg(unix)]
fn signal(status: ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(&status)
}

#[cfg(not(unix))]
fn signal(_: ExitStatus) -> Option<i32> {
    None
}

#[cfg(test)]
mod tests;
