use std::{
    env,
    ffi::OsStr,
    process::{Command, ExitStatus, Stdio},
};

use crate::{
    environment,
    error::{Error, utf8_path},
    os_text,
};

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
/// value behind it. They come on top of those that this program has. A last name without a value does not count.
///
/// `output` is what Lute calls `stdio`: with `default` this gives what the program writes, with `\r\n` as `\n`.
/// With `inherit` the program has the stdin, stdout and stderr of this one, and with `none` it has none.
pub fn run(
    program: &[u8],
    arguments: Vec<&[u8]>,
    directory: Option<&[u8]>,
    extra_variables: Vec<&[u8]>,
    output: &str,
) -> Result<Finished, Error> {
    let mut command = Command::new(os_text::from_bytes(program)?);
    for argument in arguments {
        command.arg(os_text::from_bytes(argument)?);
    }
    finish(command, directory, &extra_variables, output)
}

/// As [`run`], but has a shell run the command: `shell`, or else the one that the environment names.
pub fn run_in_shell(
    command: &[u8],
    shell: Option<&[u8]>,
    directory: Option<&[u8]>,
    extra_variables: Vec<&[u8]>,
    output: &str,
) -> Result<Finished, Error> {
    let shell = shell.map(os_text::from_bytes).transpose()?;
    let command = with_shell(os_text::from_bytes(command)?, shell);
    finish(command, directory, &extra_variables, output)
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
    output: &str,
) -> Result<Finished, Error> {
    if let Some(directory) = directory {
        command.current_dir(os_text::from_bytes(directory)?);
    }
    for change in environment::changes().values() {
        match &change.value {
            Some(value) => command.env(&change.name, value),
            None => command.env_remove(&change.name),
        };
    }
    for [name, value] in extra_variables.as_chunks().0 {
        command.env(os_text::from_bytes(name)?, os_text::from_bytes(value)?);
    }
    let kind_of_stdio = match output {
        "default" => return finish_with_output(command),
        "inherit" => Stdio::inherit,
        "none" => Stdio::null,
        _ => return Err(Error::UnknownOutput(output.to_owned())),
    };
    command
        .stdin(kind_of_stdio())
        .stdout(kind_of_stdio())
        .stderr(kind_of_stdio());
    let status = command.status().map_err(Error::Spawning)?;
    Ok((status.code(), signal(status), Vec::new(), Vec::new()))
}

/// The program finds nothing in its stdin.
fn finish_with_output(mut command: Command) -> Result<Finished, Error> {
    let output = command.output().map_err(Error::Spawning)?;
    let [stdout, stderr] = [output.stdout, output.stderr].map(with_unix_lines);
    let status = output.status;
    Ok((status.code(), signal(status), stdout, stderr))
}

fn with_unix_lines(text: Vec<u8>) -> Vec<u8> {
    let next = text.iter().skip(1).map(Some).chain([None]);
    let bytes = text.iter().zip(next);
    let kept = bytes.filter(|&(&byte, next)| (byte, next) != (b'\r', Some(&b'\n')));
    kept.map(|(&byte, _)| byte).collect()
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
