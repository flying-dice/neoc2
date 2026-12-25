use std::{
    env,
    ffi::OsStr,
    io::{self, Read},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, SyncSender},
    thread,
};

use crate::{
    MAX_TEXT_SIZE, environment,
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
/// value behind it. Later ones win: those of this program, then what a script has changed with
/// [`environment::set`], and then these.
///
/// `stdio` is as in Lute: with `default` this gives what the program writes, with `\r\n` as `\n`.
/// With `inherit` the program has the stdin, stdout and stderr of this one, and with `none` it has none.
pub fn run(
    program: &[u8],
    arguments: Vec<&[u8]>,
    directory: Option<&[u8]>,
    extra_variables: Vec<&[u8]>,
    stdio: &str,
) -> Result<Finished, Error> {
    refuse_too_long(&[&[program], &*arguments, &extra_variables])?;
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
    refuse_too_long(&[&[command], &extra_variables])?;
    let shell = shell.map(os_text::from_bytes).transpose()?;
    let command = with_shell(os_text::from_bytes(command)?, shell);
    finish(command, directory, &extra_variables, stdio)
}

/// Before the texts are copied, because a script can pass one long text many times.
fn refuse_too_long(texts: &[&[&[u8]]]) -> Result<(), Error> {
    /// More than any system gives a program: Linux up to 6 MiB, macOS 1 MiB and Windows 64 KiB.
    const MAX_SIZE: usize = 8 << 20;

    let mut sizes = texts
        .iter()
        .copied()
        .flatten()
        // As the system keeps them: with a zero at the end, and with a pointer to each.
        .map(|text| text.len() + 1 + size_of::<usize>());
    let size = sizes.try_fold(0_usize, |size, more| {
        size.checked_add(more).filter(|&size| size <= MAX_SIZE)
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
    let kind_of_stdio = match stdio {
        "default" => return finish_with_output(command),
        "inherit" => Stdio::inherit,
        "none" => Stdio::null,
        _ => return Err(Error::UnknownStdio(stdio.to_owned())),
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
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut program = command.spawn().map_err(Error::Spawning)?;
    let output = output_within(&mut program, MAX_TEXT_SIZE);
    if output.is_err() {
        // If it has ended already, that is just as good.
        let _ = program.kill();
    }
    let status = program.wait().map_err(Error::Waiting)?;
    let [stdout, stderr] = output?.map(with_unix_lines);
    Ok((status.code(), signal(status), stdout, stderr))
}

/// What the program writes to stdout and to stderr until it closes them. An error as soon as one is longer than `size`.
fn output_within(program: &mut Child, size: usize) -> Result<[Vec<u8>; 2], Error> {
    // The threads wait if this one cannot keep up.
    let (sender, receiver) = mpsc::sync_channel(1);
    let read = |place, source: Box<dyn Read + Send>| {
        let sender = sender.clone();
        thread::Builder::new().spawn(move || send_parts(source, &sender, place))
    };
    let is_piped = "both are piped";
    read(0, Box::new(program.stdout.take().expect(is_piped))).map_err(Error::ProgramOutput)?;
    read(1, Box::new(program.stderr.take().expect(is_piped))).map_err(Error::ProgramOutput)?;
    drop(sender);
    let mut both = [Vec::new(), Vec::new()];
    for (place, part) in receiver {
        let output = &mut both[place];
        let part = part.map_err(Error::ProgramOutput)?;
        if part.len() > size - output.len() {
            return Err(Error::ProgramOutput(io::ErrorKind::FileTooLarge.into()));
        }
        let has_room = output.try_reserve(part.len());
        has_room.map_err(|_| Error::ProgramOutput(io::ErrorKind::OutOfMemory.into()))?;
        output.extend(part);
    }
    Ok(both)
}

/// Sends what comes from there until its end, or until nobody receives it any more. After an error nobody does. What the
/// program has started can then still keep the pipe open, and the thread with it, but no more than a part of the output.
fn send_parts(
    mut source: impl Read,
    sender: &SyncSender<(usize, io::Result<Vec<u8>>)>,
    place: usize,
) {
    const SIZE_OF_PART: usize = 64 << 10;

    let mut part = vec![0; SIZE_OF_PART];
    loop {
        let read = match source.read(&mut part) {
            Ok(0) => return,
            Ok(size) => Ok(part[..size].to_vec()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => Err(error),
        };
        let has_failed = read.is_err();
        if sender.send((place, read)).is_err() || has_failed {
            return;
        }
    }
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
