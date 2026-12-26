//! What a question needs of the terminal, which is a different system on Windows.

use std::{
    io::{self, IsTerminal},
    time::{Duration, Instant},
};

use luau_vm::{HeldOutput, RunEnd};

use system::Input;
pub use system::{output, size, wait_until_shown};

/// The terminal of stdin and stderr while there is a question. The one who asks has it to themselves: no script can write, and nothing else in
/// this process reads.
pub struct Terminal {
    /// Goes first, so that the terminal is as before when others can write again.
    input: Input,
    /// The script may have other threads, which could write over the question, or something that looks like another one.
    _output: HeldOutput,
}

impl Terminal {
    /// Fails as busy if a question that was given up still reads.
    pub fn open() -> io::Result<Self> {
        Ok(Self {
            input: Input::open()?,
            _output: HeldOutput::new(),
        })
    }

    /// Until [`Self::start_input`], people do not see what they type, where the system allows that.
    pub fn stop_input(&mut self) -> io::Result<()> {
        self.input.stop()
    }

    /// Drops what was typed. The terminal only holds the start of a large paste, and the rest comes once there is room again. So this goes on until
    /// nothing more comes, and fails if that takes too long or the run is over.
    pub fn drop_input(&self, end: &RunEnd) -> io::Result<()> {
        const LONGEST: Duration = Duration::from_secs(10);

        drop_until_quiet(
            LONGEST,
            end,
            || self.input.drop_all(),
            || self.input.comes_more(),
        )
    }

    /// Whether to undo what a script can have done with escape sequences.
    pub fn wants_reset(&self) -> bool {
        self.input.wants_reset()
    }

    /// From now on people see what they type again.
    pub fn start_input(&mut self) -> io::Result<()> {
        self.input.start()
    }

    /// What was typed until Enter, or until people sent it without that. `None` if the run is over before that.
    pub fn read_line(&self, end: &RunEnd) -> io::Result<Option<String>> {
        if end.is_over() {
            // On Windows, a read that has begun would keep the next question from being asked.
            return Ok(None);
        }
        self.input.read_line(end)
    }
}

/// Whether somebody can see a question and answer it, both at the same terminal. What a script wrote into a pipe can come to the same terminal after the
/// question, such as with `| tee log`, and look like another one. So nobody is asked then.
pub fn can_prompt() -> bool {
    let comes_no_output_later = || io::stdout().is_terminal() || !system::stdout_may_delay_output();
    io::stdin().is_terminal()
        && io::stderr().is_terminal()
        && system::is_one_terminal()
        && comes_no_output_later()
}

/// Without input for this long, a paste is over.
const QUIET: Duration = Duration::from_millis(50);

/// See [`Terminal::drop_input`]. `comes_more` waits for [`QUIET`].
fn drop_until_quiet(
    longest: Duration,
    end: &RunEnd,
    drop_all: impl Fn() -> io::Result<()>,
    comes_more: impl Fn() -> io::Result<bool>,
) -> io::Result<()> {
    let start = Instant::now();
    while start.elapsed() < longest && !end.is_over() {
        drop_all()?;
        // The run can have ended while this waited.
        if !comes_more()? && !end.is_over() {
            return Ok(());
        }
    }
    Err(io::Error::other("the terminal does not stop sending"))
}

/// Another program can have set the terminal for itself. neoc does not change that, and does not ask then.
fn unusable_settings() -> io::Error {
    io::Error::other("the terminal has unusual settings")
}

/// Of what people see without going back.
pub struct Size {
    pub rows: usize,
    pub columns: usize,
}

impl Size {
    /// `None` for a terminal that does not know it.
    fn new(rows: usize, columns: usize) -> Option<Self> {
        (rows > 0 && columns > 0).then_some(Self { rows, columns })
    }
}

#[cfg(unix)]
mod system {
    use std::{
        fs::File,
        io::{self, PipeWriter, Read, Write},
        os::{fd::AsFd, unix::fs::FileTypeExt},
        pin::pin,
        sync::Arc,
        task::{Context, Wake},
    };

    use rustix::{
        event::{PollFd, PollFlags, poll},
        fs::{Mode, OFlags, fstat, open},
        io::Errno,
        process::getsid,
        pty::ptsname,
        termios::{
            InputModes, LocalModes, OptionalActions, OutputModes, QueueSelector, SpecialCodeIndex,
            Termios, tcdrain, tcflush, tcgetattr, tcgetsid, tcgetwinsize, tcsetattr, ttyname,
        },
    };

    use luau_vm::RunEnd;

    use super::{QUIET, Size, unusable_settings};

    /// The terminal behind stdin.
    pub struct Input {
        /// Opened for this, so that a read never waits: another program can take what is there first. For stdin itself, that would change it for
        /// all programs that have it.
        terminal: File,
        /// What people get back when they can type again.
        before: Option<Termios>,
    }

    impl Input {
        pub fn open() -> io::Result<Self> {
            Ok(Self {
                terminal: open_terminal_of_stdin()?,
                before: None,
            })
        }

        /// From here on the terminal does not show what people type. That would come between the question and its answer, and a script can make the
        /// terminal itself type by asking it something.
        pub fn stop(&mut self) -> io::Result<()> {
            // Before anything else, because this waits if neoc runs in the background of a shell. The settings are those
            // for the shell until neoc is in front.
            wait_until_shown()?;
            let before = tcgetattr(&self.terminal)?;
            if !is_usual(&before) {
                return Err(unusable_settings());
            }
            let mut silent = before.clone();
            // Without lines, so that `poll` sees each letter. Without signals, because Ctrl+C would leave the terminal
            // like this. It works again a moment later.
            silent.local_modes -= LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG;
            silent.special_codes[SpecialCodeIndex::VMIN] = 1;
            silent.special_codes[SpecialCodeIndex::VTIME] = 0;
            tcsetattr(&self.terminal, OptionalActions::Now, &silent)?;
            self.before = Some(before);
            Ok(())
        }

        pub fn drop_all(&self) -> io::Result<()> {
            Ok(tcflush(&self.terminal, QueueSelector::IFlush)?)
        }

        /// Whether something comes within [`QUIET`].
        pub fn comes_more(&self) -> io::Result<bool> {
            let mut state = [PollFd::new(&self.terminal, PollFlags::IN)];
            poll(&mut state, Some(&QUIET.try_into().unwrap()))?;
            let found = state[0].revents();
            // Such as on macOS, which cannot wait for `/dev/tty`.
            if !(found - PollFlags::IN).is_empty() {
                return Err(io::Error::other("the terminal does not say what is typed"));
            }
            Ok(!found.is_empty())
        }

        /// All terminals here are taken to obey escape sequences.
        pub fn wants_reset(&self) -> bool {
            true
        }

        pub fn start(&mut self) -> io::Result<()> {
            if let Some(before) = &self.before {
                tcsetattr(&self.terminal, OptionalActions::Flush, before)?;
            }
            // Only now, so that `drop` tries again if this has failed.
            self.before = None;
            Ok(())
        }

        pub fn read_line(&self, end: &RunEnd) -> io::Result<Option<String>> {
            // A read that has begun would take the answer to the next question if this one is given up. So it only begins once there is something.
            // What wakes this for the end is a pipe, because the system can wait for that and for the terminal together.
            let (wakes, waker) = io::pipe()?;
            let waker = Arc::new(PipeWaker(waker)).into();
            let mut over = pin!(end.over());
            loop {
                if over
                    .as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_ready()
                {
                    return Ok(None);
                }
                let mut state = [
                    PollFd::new(&self.terminal, PollFlags::IN),
                    PollFd::new(&wakes, PollFlags::IN),
                ];
                match poll(&mut state, None) {
                    Err(Errno::INTR) => continue,
                    result => result?,
                };
                if state[0].revents().is_empty() {
                    continue;
                }
                // More than a terminal gives at once.
                let mut line = [0; 8192];
                // Only once, because people can also send what they have typed without Enter.
                match (&self.terminal).read(&mut line) {
                    // Something else was faster.
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                        ) => {}
                    size => {
                        let line = String::from_utf8_lossy(&line[..size?]);
                        return Ok(Some(line.into_owned()));
                    }
                }
            }
        }
    }

    struct PipeWaker(PipeWriter);

    impl Wake for PipeWaker {
        fn wake(self: Arc<Self>) {
            // The pipe has room for this one byte, and its other end is there for as long as somebody waits.
            let _ = (&self.0).write(&[0]);
        }
    }

    /// Whether people see a question as neoc writes it, and can answer it.
    fn is_usual(settings: &Termios) -> bool {
        // It gives whole lines, and shows what people type.
        let gives_lines = LocalModes::ICANON | LocalModes::ECHO;
        // Enter ends a line.
        let changes_enter = InputModes::IGNCR | InputModes::INLCR;
        // Each new line starts on the left, and nothing else is changed, as `OLCUC` does with letters.
        let shows_lines = OutputModes::OPOST | OutputModes::ONLCR;
        settings.local_modes.contains(gives_lines)
            && settings.input_modes.contains(InputModes::ICRNL)
            && !settings.input_modes.intersects(changes_enter)
            && settings.output_modes == shows_lines
    }

    impl Drop for Input {
        fn drop(&mut self) {
            if let Some(before) = &self.before {
                let _ = tcsetattr(&self.terminal, OptionalActions::Now, before);
            }
        }
    }

    /// Opens it anew, to read without waiting.
    fn open_terminal_of_stdin() -> io::Result<File> {
        let stdin = io::stdin();
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
        let expected = fstat(&stdin)?;
        let by_name = || {
            let found = open(ttyname(&stdin, Vec::new())?, flags, Mode::empty())?;
            let is_same = fstat(&found)?.st_rdev == expected.st_rdev;
            is_same.then_some(found).ok_or(Errno::NODEV)
        };
        // Such as in a container, where the terminal has no name.
        let of_our_session = |error| {
            if tcgetsid(&stdin) != getsid(None) {
                return Err(error);
            }
            open("/dev/tty", flags, Mode::empty())
        };
        Ok(by_name().or_else(of_our_session)?.into())
    }

    /// Whether stdin and stderr are the same.
    pub fn is_one_terminal() -> bool {
        let is_same_file = || {
            let [input, output] = [fstat(io::stdin()).ok()?, fstat(io::stderr()).ok()?];
            Some((input.st_dev, input.st_ino) == (output.st_dev, output.st_ino))
        };
        // One of them can be `/dev/tty`, which is the terminal of our session by another name. A session has only one.
        let is_of_our_session = || {
            let ours = getsid(None).ok()?;
            let is_ours = |found| found == Ok(ours);
            Some(is_ours(tcgetsid(io::stdin())) && is_ours(tcgetsid(io::stderr())))
        };
        // For the end that a terminal program has, as opposed to the programs in it, the two above say nothing.
        let is_other_end =
            ptsname(io::stdin(), Vec::new()).is_ok() || ptsname(io::stderr(), Vec::new()).is_ok();
        !is_other_end && (is_same_file() == Some(true) || is_of_our_session() == Some(true))
    }

    /// Also for a socket, or if the system does not say.
    pub fn stdout_may_delay_output() -> bool {
        let stdout = io::stdout().as_fd().try_clone_to_owned();
        let found = stdout.and_then(|stdout| File::from(stdout).metadata());
        found.map_or(true, |found| {
            !found.is_file() && !found.file_type().is_char_device()
        })
    }

    /// Where to write a question.
    pub fn output() -> io::Result<File> {
        Ok(io::stderr().as_fd().try_clone_to_owned()?.into())
    }

    /// `None` if the terminal does not say it.
    pub fn size() -> io::Result<Option<Size>> {
        let found = tcgetwinsize(io::stderr()).ok();
        Ok(found.and_then(|size| Size::new(size.ws_row.into(), size.ws_col.into())))
    }

    /// Returns once the terminal has all that was written. It can hold that back, such as after Ctrl+S.
    pub fn wait_until_shown() -> io::Result<()> {
        Ok(tcdrain(io::stderr())?)
    }
}

#[cfg(windows)]
mod system {
    use std::{
        fs::File,
        io::{self, BufRead, BufReader},
        os::windows::io::{AsHandle, AsRawHandle},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        thread,
    };

    use tokio::sync::oneshot;
    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_ECHO_INPUT,
        ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT,
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WRAP_AT_EOL_OUTPUT, FlushConsoleInputBuffer,
        GetConsoleMode, GetConsoleScreenBufferInfo, GetNumberOfConsoleInputEvents,
    };

    use luau_vm::RunEnd;

    use super::{QUIET, Size, unusable_settings};

    /// The console. It only shows what people type once somebody reads it. All programs in it share its modes, and those
    /// stay as they are if a key ends neoc. So neoc changes none.
    pub struct Input {
        reader: Arc<OnlyReader>,
        /// Not `io::stdin`, which can still hold what it read for the script.
        console: File,
        output_mode: u32,
    }

    /// Nothing ends a read that has begun. If its question is given up, it takes what is typed next, which could be the answer to another question. So
    /// whoever asks has this before anything is shown, and a read keeps it until somebody has pressed Enter. Nobody can ask before.
    struct OnlyReader;

    static HAS_READER: AtomicBool = AtomicBool::new(false);

    impl OnlyReader {
        fn new() -> io::Result<Arc<Self>> {
            if HAS_READER.swap(true, Ordering::Acquire) {
                return Err(io::Error::new(
                    io::ErrorKind::ResourceBusy,
                    "an earlier question still waits for its answer",
                ));
            }
            Ok(Arc::new(Self))
        }
    }

    impl Drop for OnlyReader {
        fn drop(&mut self) {
            HAS_READER.store(false, Ordering::Release);
        }
    }

    impl Input {
        pub fn open() -> io::Result<Self> {
            Ok(Self {
                reader: OnlyReader::new()?,
                console: io::stdin().as_handle().try_clone_to_owned()?.into(),
                output_mode: 0,
            })
        }

        /// Changes nothing, because the console only shows what people type once somebody reads it. But this refuses one with unusual modes, and notes
        /// for [`Self::wants_reset`] what it obeys.
        pub fn stop(&mut self) -> io::Result<()> {
            let input_mode = mode(&self.console)?;
            let output_mode = mode(&output()?)?;
            let gives_lines = ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT;
            let shows_lines = ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT;
            let is_usual = input_mode & gives_lines == gives_lines
                && output_mode & shows_lines == shows_lines
                // With it, a new line does not start on the left.
                && output_mode & DISABLE_NEWLINE_AUTO_RETURN == 0;
            if !is_usual {
                return Err(unusable_settings());
            }
            self.output_mode = output_mode;
            Ok(())
        }

        pub fn drop_all(&self) -> io::Result<()> {
            // SAFETY: the handle is open.
            check(unsafe { FlushConsoleInputBuffer(self.console.as_raw_handle()) })
        }

        /// Whether something has come after [`QUIET`].
        #[expect(
            clippy::disallowed_methods,
            reason = "it is short, and `drop_until_quiet` looks at the end after it"
        )]
        pub fn comes_more(&self) -> io::Result<bool> {
            thread::sleep(QUIET);
            let mut count = 0;
            let console = self.console.as_raw_handle();
            // SAFETY: the handle is open, and the call only writes the number.
            check(unsafe { GetNumberOfConsoleInputEvents(console, &mut count) })?;
            Ok(count > 0)
        }

        /// If the console does not obey escape sequences, a script could change nothing with them, and it would show ours.
        pub fn wants_reset(&self) -> bool {
            self.output_mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0
        }

        pub fn start(&mut self) -> io::Result<()> {
            Ok(())
        }

        pub fn read_line(&self, end: &RunEnd) -> io::Result<Option<String>> {
            let console = self.console.try_clone()?;
            let reader = self.reader.clone();
            let (sender, line) = oneshot::channel();
            let end_of_run = end.clone();
            thread::Builder::new().spawn(move || {
                // Nobody waits for this any more if the run has ended while the thread started.
                if end_of_run.is_over() {
                    return;
                }
                let line = read_line(&console);
                // First, because the next question can come as soon as this one has its answer.
                drop(reader);
                // It fails if nobody waits for this any more.
                let _ = sender.send(line);
            })?;
            match end.wait(line) {
                Some(Ok(line)) => line.map(Some),
                Some(Err(_)) => Err(io::Error::other("the answer was lost")),
                None => Ok(None),
            }
        }
    }

    fn read_line(input: &File) -> io::Result<String> {
        let mut line = String::new();
        BufReader::new(input).read_line(&mut line)?;
        Ok(line)
    }

    fn mode(console: &File) -> io::Result<u32> {
        let mut mode = 0;
        // SAFETY: the handle is open, and the call only writes the mode.
        check(unsafe { GetConsoleMode(console.as_raw_handle(), &mut mode) })?;
        Ok(mode)
    }

    fn check(is_done: i32) -> io::Result<()> {
        if is_done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// A program has only one console here.
    pub fn is_one_terminal() -> bool {
        true
    }

    /// Also if the system does not say, as for `NUL`.
    pub fn stdout_may_delay_output() -> bool {
        let stdout = io::stdout().as_handle().try_clone_to_owned();
        let found = stdout.and_then(|stdout| File::from(stdout).metadata());
        found.map_or(true, |found| !found.is_file())
    }

    /// Where to write a question: what the console shows now. `stderr` can lead to something that it could show instead.
    pub fn output() -> io::Result<File> {
        File::options().read(true).write(true).open("CONOUT$")
    }

    /// Fails if a line can be longer than the window is wide, because then a part of it is not visible.
    pub fn size() -> io::Result<Option<Size>> {
        let output = output()?;
        let mut found = CONSOLE_SCREEN_BUFFER_INFO::default();
        // SAFETY: the handle is open, and the call only writes what it found.
        check(unsafe { GetConsoleScreenBufferInfo(output.as_raw_handle(), &mut found) })?;
        let window = found.srWindow;
        let length = |first, last| i32::from(last) - i32::from(first) + 1;
        let (rows, columns) = (
            length(window.Top, window.Bottom),
            length(window.Left, window.Right),
        );
        if columns != i32::from(found.dwSize.X) {
            return Err(unusable_settings());
        }
        Ok(Size::new(
            rows.try_into().unwrap_or(0),
            columns.try_into().unwrap_or(0),
        ))
    }

    /// Writing itself waits for that.
    pub fn wait_until_shown() -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn input_is_dropped_until_nothing_more_comes() {
        let (dropped, left) = (Cell::new(0), Cell::new(3));
        let drop_all = || {
            dropped.set(dropped.get() + 1);
            Ok(())
        };
        let comes_more = || Ok(left.replace(left.get() - 1) > 0);
        drop_until_quiet(Duration::MAX, &RunEnd::new(), drop_all, comes_more).unwrap();
        assert_eq!((dropped.get(), left.get()), (4, -1));
    }

    #[test]
    fn input_that_never_stops_is_dropped_until_the_run_is_over() {
        let end = RunEnd::new();
        let dropped = Cell::new(0);
        let drop_all = || {
            dropped.set(dropped.get() + 1);
            if dropped.get() == 3 {
                end.end();
            }
            Ok(())
        };
        assert!(drop_until_quiet(Duration::MAX, &end, drop_all, || Ok(true)).is_err());
        assert_eq!(dropped.get(), 3);
        let too_long = drop_until_quiet(Duration::ZERO, &RunEnd::new(), || Ok(()), || Ok(true));
        assert!(too_long.is_err());
    }

    #[test]
    fn input_that_stops_as_the_run_ends_is_for_no_question() {
        let end = RunEnd::new();
        let comes_more = || {
            end.end();
            Ok(false)
        };
        assert!(drop_until_quiet(Duration::MAX, &end, || Ok(()), comes_more).is_err());
    }
}
