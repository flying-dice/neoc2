//! The program that runs, and others that it starts.

use std::{
    borrow::Cow,
    cell::RefCell,
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs, io,
    path::PathBuf,
    process::{Command, ExitStatus, Stdio},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

use output::output_of;
use tokio::{
    process::Child,
    runtime::{Builder, Runtime},
};

use crate::{
    MAX_TEXT_SIZE, environment,
    error::{Error, shown},
    handles,
    order::{Kind, let_others_first},
    os_text,
    thread_bound::OnItsThread,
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
        None => home_of_account().map(|home| os_text::into_bytes(home.into())),
    };
    home.ok_or(Error::NoHomeDirectory)
}

/// What the system has noted for the user. `env::home_dir` first looks at a variable that a script can have removed.
#[cfg(unix)]
fn home_of_account() -> Option<PathBuf> {
    use nix::unistd::{Uid, User};

    let user = User::from_uid(Uid::effective()).ok().flatten()?;
    Some(user.dir)
}

#[cfg(windows)]
fn home_of_account() -> Option<PathBuf> {
    known_folders::get_known_folder_path(known_folders::KnownFolder::Profile)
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
pub type Finished = ((Option<i32>, Option<i32>), (Vec<u8>, Vec<u8>));

/// Starts a program, and gives a number for [`finish`]. As in Lute, it runs from here on, whatever the script does next.
///
/// It runs in `directory`, or else where this program does. Its environment is the one of [`crate::environment`] with `variables` on top:
/// the name of each, and its value behind it. Of two with one name, the later one counts.
///
/// `stdio` is as in Lute: with `default`, [`finish`] gives what the program writes, with `\r\n` as `\n`,
/// and its stdin is empty.
/// With `inherit` the program has the stdin, stdout and stderr of this one, and with `none` all three
/// lead nowhere.
pub fn start(
    program: &[u8],
    arguments: Vec<&[u8]>,
    directory: Option<&[u8]>,
    variables: Vec<&[u8]>,
    stdio: &str,
) -> Result<usize, Error> {
    refuse_too_long(&[&[program], &*arguments, directory.as_slice(), &variables])?;
    let arguments: Vec<_> =
        (arguments.into_iter().map(text_for_program)).collect::<Result<_, _>>()?;
    let program = path_for_program(program)?;
    start_with(&program, &arguments, directory, &variables, stdio)
}

/// As [`start`], but has a shell run the command: `shell`, or else the one that every such system has.
pub fn start_in_shell(
    command: &[u8],
    shell: Option<&[u8]>,
    directory: Option<&[u8]>,
    variables: Vec<&[u8]>,
    stdio: &str,
) -> Result<usize, Error> {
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
    let shell = path_for_program(shell.unwrap_or(default_shell.as_bytes()))?;
    let arguments = [OsStr::new(option).into(), text_for_program(command)?];
    start_with(&shell, &arguments, directory, &variables, stdio)
}

/// Waits until the program has ended. Others that it has started can go on. It can be waited for once, and only on the thread that has started it.
///
/// If this is dropped before, the program is ended too. A script cannot do that, but the end of its VM does.
pub async fn finish(program: usize) -> Result<Finished, Error> {
    let _on_its_thread = OnItsThread::new();
    let started = STARTED.with_borrow_mut(|started| started.remove(&program));
    let mut started = started.ok_or(Error::Closed)?;
    let (status, [stdout, stderr]) = if started.stdout.is_some() {
        output_of(started, MAX_TEXT_SIZE).await?
    } else {
        let status = started.wait().await.map_err(Error::Waiting)?;
        (status, [Vec::new(), Vec::new()])
    };
    let_others_first(Kind::Program).await;
    #[cfg(unix)]
    let_earlier_programs_first(program).await;
    let [stdout, stderr] = [stdout, stderr].map(with_unix_lines);
    Ok(((status.code(), signal(status)), (stdout, stderr)))
}

/// libuv looks at all programs together when some have ended, in the order in which they were started. On Windows, the system tells of each when it ends.
#[cfg(unix)]
async fn let_earlier_programs_first(program: usize) {
    use std::{
        future::poll_fn,
        task::{Poll, Waker},
    };

    thread_local! {
        /// Those that have ended, but whose results nobody has yet.
        static ENDED: RefCell<BTreeMap<usize, Waker>> = RefCell::default();
    }

    /// Lets the next one go on, also if nobody waits for this one any more.
    struct Ended(usize);

    impl Drop for Ended {
        fn drop(&mut self) {
            let next = ENDED.with_borrow_mut(|ended| {
                ended.remove(&self.0);
                ended.values().next().cloned()
            });
            if let Some(next) = next {
                next.wake();
            }
        }
    }

    ENDED.with_borrow_mut(|ended| ended.insert(program, Waker::noop().clone()));
    let _ended = Ended(program);
    // The others that have ended get here too, but can be one behind.
    tokio::task::yield_now().await;
    tokio::task::yield_now().await;
    poll_fn(|context| {
        ENDED.with_borrow_mut(|ended| {
            if ended
                .first_key_value()
                .is_some_and(|(&first, _)| first == program)
            {
                return Poll::Ready(());
            }
            ended.insert(program, context.waker().clone());
            Poll::Pending
        })
    })
    .await;
}

/// Whether a program was ever started that has the stdin of this one. It could get what is typed next, also after its end, because others that it has started have
/// that stdin too.
#[doc(hidden)]
pub fn has_shared_input() -> bool {
    HAS_SHARED_INPUT.load(Relaxed)
}

static HAS_SHARED_INPUT: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Those that [`finish`] was not called for yet.
    static STARTED: RefCell<BTreeMap<usize, Child>> = RefCell::default();
}

/// Tokio only starts a program where a runtime is around, but a script starts one before it waits for anything. So there is one beside it, which
/// notices the ends of programs and what they write.
static RUNTIME: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
    let mut builder = Builder::new_multi_thread();
    builder.worker_threads(1).enable_io().enable_time().build()
});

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
    size.map(|_| ())
        .ok_or_else(|| Error::Spawning(io::ErrorKind::ArgumentListTooLong.into()))
}

/// The name of a program or a folder.
fn path_for_program(bytes: &[u8]) -> Result<Cow<'_, OsStr>, Error> {
    os_text::from_bytes(bytes).ok_or_else(|| Error::Spawning(io::ErrorKind::InvalidInput.into()))
}

/// An argument or a variable. On Windows, what is not UTF-8 has these words in Lute, because libuv has none for it.
fn text_for_program(bytes: &[u8]) -> Result<Cow<'_, OsStr>, Error> {
    os_text::from_bytes(bytes)
        .ok_or_else(|| Error::Spawning(io::Error::other("Unknown system error -1")))
}

fn start_with(
    program: &OsStr,
    arguments: &[Cow<'_, OsStr>],
    directory: Option<&[u8]>,
    variables: &[&[u8]],
    stdio: &str,
) -> Result<usize, Error> {
    let directory = directory.map(path_for_program).transpose()?;
    let variables = read_variables(variables)?;
    let new_command = |program: &OsStr| {
        let [stdin, stdout, stderr] = match stdio {
            "default" => [Stdio::null(), Stdio::piped(), Stdio::piped()],
            "inherit" => [(); 3].map(|()| Stdio::inherit()),
            "none" => [(); 3].map(|()| Stdio::null()),
            _ => return Err(Error::UnknownStdio(shown(stdio.as_bytes()))),
        };
        let mut command = new_command(program, directory.as_deref(), &variables)?;
        if let Some(directory) = &directory {
            command.current_dir(directory);
        }
        command.stdin(stdin).stdout(stdout).stderr(stderr);
        let mut command = tokio::process::Command::from(command);
        command.kill_on_drop(true);
        Ok(command)
    };
    let mut command = new_command(program)?;
    command.args(arguments);
    let runtime = RUNTIME.as_ref();
    let _entered = runtime
        .map_err(|error| Error::Spawning(error.kind().into()))?
        .enter();
    let number = handles::next_number()?;
    let started = command.spawn();
    // On Linux, a file that the system cannot start is a script for the shell, as in Lute.
    #[cfg(target_os = "linux")]
    let started = if !is_no_program(&started) {
        started
    } else if program.as_encoded_bytes().contains(&b'/') {
        let mut shell = new_command(OsStr::new("/bin/sh"))?;
        shell.arg(program).args(arguments).spawn()
    } else {
        // Rust has another function of C look for the program then, which does the same.
        match env::var_os("PATH") {
            Some(path) => command.env("PATH", path),
            None => command.env_remove("PATH"),
        };
        command.spawn()
    };
    let program = started.map_err(Error::Spawning)?;
    HAS_SHARED_INPUT.fetch_or(stdio == "inherit", Relaxed);
    STARTED.with_borrow_mut(|started| started.insert(number, program));
    Ok(number)
}

#[cfg(target_os = "linux")]
fn is_no_program(started: &io::Result<Child>) -> bool {
    let error = started.as_ref().err().and_then(io::Error::raw_os_error);
    error == Some(nix::errno::Errno::ENOEXEC as i32)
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
fn new_command(
    program: &OsStr,
    _: Option<&OsStr>,
    variables: &[Variable],
) -> Result<Command, Error> {
    let mut command = Command::new(program);
    // Otherwise the program has them in the order in which this one has them.
    if let Some(all) = environment::changed_with(variables) {
        command.env_clear().envs(all);
    }
    Ok(command)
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
    let changed = environment::changed_with(variables);
    let path = match &changed {
        Some(all) => {
            let mut paths =
                (all.iter().rev()).filter(|(name, _)| name.eq_ignore_ascii_case("PATH"));
            paths.next().map(|(_, path)| path.clone())
        }
        None => env::var_os("PATH"),
    };
    let looks_here_first = environment::get(b"NoDefaultCurrentDirectoryInExePath")?.is_none();
    let program = search::find(
        program,
        &directory,
        looks_here_first,
        &path.unwrap_or_default(),
    );
    let program = program.ok_or_else(|| Error::Spawning(io::ErrorKind::NotFound.into()))?;
    let mut command = Command::new(program);
    if let Some(all) = changed {
        command.env_clear().envs(all);
    }
    Ok(command)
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
