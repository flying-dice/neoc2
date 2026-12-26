//! The program that runs, and others that it starts. Those that wait for one need tokio around them.

use std::{
    borrow::Cow,
    env,
    ffi::OsStr,
    fs, io,
    panic::resume_unwind,
    process::{Command, ExitStatus, Stdio},
};

use output::output_of;

use crate::{
    MAX_TEXT_SIZE, environment,
    error::{Error, shown},
    os_text,
};

mod output;
#[cfg(windows)]
mod search;

/// The folder that the program runs in.
pub fn current_directory() -> Result<Vec<u8>, Error> {
    let directory = env::current_dir().map_err(Error::CurrentDirectory)?;
    Ok(os_text::into_bytes(directory.into()))
}

/// The home folder of the user: what the variables say, or else the system.
pub fn home_directory() -> Result<Vec<u8>, Error> {
    let (variable, least_size) = if cfg!(windows) {
        ("USERPROFILE", 3)
    } else {
        ("HOME", 0)
    };
    let home = match environment::get(variable.as_bytes())? {
        Some(home) => Some(home).filter(|home| home.len() >= least_size),
        None => env::home_dir().map(|home| os_text::into_bytes(home.into())),
    };
    home.ok_or(Error::NoHomeDirectory)
}

/// The file of the running program.
pub fn executable_path() -> Result<Vec<u8>, Error> {
    let mut path = env::current_exe();
    if cfg!(target_os = "macos") {
        // There it can be a link. Linux has followed it, and Lute does not on Windows.
        path = path.and_then(fs::canonicalize);
    }
    Ok(os_text::into_bytes(
        path.map_err(Error::ExecutablePath)?.into(),
    ))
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
    let arguments: Vec<_> =
        (arguments.into_iter().map(text_for_program)).collect::<Result<_, _>>()?;
    let program = text_for_program(program)?;
    finish(&program, &arguments, directory, &variables, stdio).await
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
    let (default_shell, option) = if cfg!(windows) {
        ("cmd.exe", "/c")
    } else {
        ("/bin/sh", "-c")
    };
    let shell = text_for_program(shell.unwrap_or(default_shell.as_bytes()))?;
    let arguments = [OsStr::new(option).into(), text_for_program(command)?];
    finish(&shell, &arguments, directory, &variables, stdio).await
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

fn text_for_program(bytes: &[u8]) -> Result<Cow<'_, OsStr>, Error> {
    os_text::from_bytes(bytes).ok_or_else(|| Error::Spawning(io::ErrorKind::InvalidInput.into()))
}

async fn finish(
    program: &OsStr,
    arguments: &[Cow<'_, OsStr>],
    directory: Option<&[u8]>,
    variables: &[&[u8]],
    stdio: &str,
) -> Result<Finished, Error> {
    let given_stdio: Option<fn() -> Stdio> = match stdio {
        "default" => None,
        "inherit" => Some(Stdio::inherit),
        "none" => Some(Stdio::null),
        _ => return Err(Error::UnknownStdio(shown(stdio.as_bytes()))),
    };
    let directory = directory.map(text_for_program).transpose()?;
    let variables = read_variables(variables)?;
    let mut command = new_command(program, directory.as_deref(), &variables)?;
    command.args(arguments).env_clear().envs(variables);
    if let Some(directory) = directory {
        command.current_dir(&*directory);
    }
    let mut command = tokio::process::Command::from(command);
    command.kill_on_drop(true);
    let work = match given_stdio {
        None => tokio::spawn(finish_with_output(command)),
        Some(stdio) => tokio::spawn(finish_without_output(command, stdio)),
    };
    // Nobody cancels it but the runtime at its end, and then nobody waits here either.
    work.await
        .unwrap_or_else(|error| resume_unwind(error.into_panic()))
}

/// The name and the value of a variable.
type Variable<'a> = (Cow<'a, OsStr>, Cow<'a, OsStr>);

fn read_variables<'a>(variables: &[&'a [u8]]) -> Result<Vec<Variable<'a>>, Error> {
    let (variables, rest) = variables.as_chunks();
    if let [name] = rest {
        return Err(Error::VariableWithoutValue(shown(name)));
    }
    // As in Lute, any name goes to the program as it is.
    let variables = variables
        .iter()
        .map(|[name, value]| Ok((text_for_program(name)?, text_for_program(value)?)));
    variables.collect()
}

/// Rust looks for the program as Lute does: in the `PATH` that the program will have.
#[cfg(not(windows))]
fn new_command(program: &OsStr, _: Option<&OsStr>, _: &[Variable]) -> Result<Command, Error> {
    Ok(Command::new(program))
}

#[cfg(windows)]
fn new_command(
    program: &OsStr,
    directory: Option<&OsStr>,
    variables: &[Variable],
) -> Result<Command, Error> {
    let directory = match directory {
        Some(directory) => directory.into(),
        None => env::current_dir().map_err(Error::Spawning)?,
    };
    let paths = variables.iter().rev();
    let mut paths = paths.filter(|(name, _)| name.eq_ignore_ascii_case("PATH"));
    let path = paths.next().map_or(OsStr::new(""), |(_, path)| path);
    let program = search::find(program, &directory, path);
    let program = program.ok_or_else(|| Error::Spawning(io::ErrorKind::NotFound.into()))?;
    Ok(Command::new(program))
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
