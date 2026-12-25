use std::{
    env,
    ffi::OsStr,
    process::{Command, ExitStatus, Stdio},
};

use output::{Outputs, run_outside_tokio};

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

/// The home folder of the user. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn home_directory() -> Result<String, Error> {
    utf8_path(&env::home_dir().ok_or(Error::NoHomeDirectory)?)
}

/// The file of the running program. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn executable_path() -> Result<String, Error> {
    utf8_path(&env::current_exe().map_err(Error::ExecutablePath)?)
}

/// How a program ended: its status, or the signal that ended it, then what it wrote to stdout and to stderr.
pub type Finished = (Option<i32>, Option<i32>, Vec<u8>, Vec<u8>);

/// Runs a program and waits until it has ended.
///
/// It runs in `directory`, or else where this program does. `extra_variables` has names of variables, each with its
/// value behind it. Later ones win: those of this program, then what a script has changed with
/// [`environment::set`], and then these.
///
/// `stdio` is as in Lute: with `default` this gives what the program writes, with `\r\n` as `\n`,
/// and its stdin is empty.
/// With `inherit` the program has the stdin, stdout and stderr of this one, and with `none` all three
/// lead nowhere.
pub fn run(
    program: &[u8],
    arguments: Vec<&[u8]>,
    directory: Option<&[u8]>,
    extra_variables: Vec<&[u8]>,
    stdio: &str,
) -> Result<Finished, Error> {
    refuse_too_long(&[
        &[program],
        &*arguments,
        directory.as_slice(),
        &extra_variables,
    ])?;
    let mut command = Command::new(os_text::from_bytes(program)?);
    for argument in arguments {
        command.arg(os_text::from_bytes(argument)?);
    }
    finish(command, directory, &extra_variables, stdio)
}

/// As [`run`], but has a shell run the command: `shell`, or else the one that the environment names.
pub fn run_in_shell(
    command: &[u8],
    shell: Option<&[u8]>,
    directory: Option<&[u8]>,
    extra_variables: Vec<&[u8]>,
    stdio: &str,
) -> Result<Finished, Error> {
    refuse_too_long(&[
        shell.as_slice(),
        &[command],
        directory.as_slice(),
        &extra_variables,
    ])?;
    let shell = shell.map(os_text::from_bytes).transpose()?;
    let command = with_shell(os_text::from_bytes(command)?, shell);
    finish(command, directory, &extra_variables, stdio)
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
    let of_user = environment::value(OsStr::new("SHELL"));
    let shell = shell.or(of_user.as_deref());
    let mut shell_command = Command::new(shell.unwrap_or(OsStr::new("/bin/sh")));
    shell_command.arg("-c").arg(command);
    shell_command
}

#[cfg(windows)]
fn with_shell(command: &OsStr, shell: Option<&OsStr>) -> Command {
    use std::{os::windows::process::CommandExt, path::Path};

    let of_system = environment::value(OsStr::new("COMSPEC"));
    let shell = shell.or(of_system.as_deref());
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

fn finish(
    mut command: Command,
    directory: Option<&[u8]>,
    extra_variables: &[&[u8]],
    stdio: &str,
) -> Result<Finished, Error> {
    if let Some(directory) = directory {
        command.current_dir(os_text::from_bytes(directory)?);
    }
    environment::give_to(&mut command, extra_variables)?;
    match stdio {
        "default" => run_outside_tokio(|| finish_with_output(command)).map_err(Error::Spawning)?,
        "inherit" => finish_without_output(command, Stdio::inherit),
        "none" => finish_without_output(command, Stdio::null),
        _ => Err(Error::UnknownStdio(shown(stdio.as_bytes()))),
    }
}

fn finish_without_output(
    mut command: Command,
    kind_of_stdio: fn() -> Stdio,
) -> Result<Finished, Error> {
    command
        .stdin(kind_of_stdio())
        .stdout(kind_of_stdio())
        .stderr(kind_of_stdio());
    let mut program = command.spawn().map_err(Error::Spawning)?;
    let status = program.wait().map_err(Error::Waiting)?;
    Ok((status.code(), signal(status), Vec::new(), Vec::new()))
}

/// The program finds nothing in its stdin.
fn finish_with_output(mut command: Command) -> Result<Finished, Error> {
    command.stdin(Stdio::null());
    let outputs = Outputs::of(&mut command).map_err(Error::Spawning)?;
    let mut program = command.spawn().map_err(Error::Spawning)?;
    // It would keep the pipes open.
    drop(command);
    let output = outputs.read(MAX_TEXT_SIZE, &mut program);
    if output.is_err() {
        // If it has ended already, that is just as good.
        let _ = program.kill();
    }
    let status = program.wait().map_err(Error::Waiting)?;
    let [stdout, stderr] = output.map_err(Error::ProgramOutput)?.map(with_unix_lines);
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
