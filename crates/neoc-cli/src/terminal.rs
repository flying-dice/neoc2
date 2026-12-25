//! What a question needs of the terminal, which is a different system on Windows.

use std::{
    io::{self, IsTerminal},
    time::{Duration, Instant},
};

pub use system::{Terminal, output, size, wait_until_shown};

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

/// Drops what was typed. The terminal only holds the start of a large paste, and the rest comes once there is room
/// again. So this goes on until nothing more comes, and fails if that takes too long. `comes_more` waits for [`QUIET`].
fn drop_until_quiet(
    drop_all: impl Fn() -> io::Result<()>,
    comes_more: impl Fn() -> io::Result<bool>,
) -> io::Result<()> {
    const LONGEST: Duration = Duration::from_secs(10);

    let start = Instant::now();
    while start.elapsed() < LONGEST {
        drop_all()?;
        if !comes_more()? {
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
        io::{self, Read},
        os::{fd::AsFd, unix::fs::FileTypeExt},
    };

    use rustix::{
        event::{PollFd, PollFlags, poll},
        fs::fstat,
        io::Errno,
        process::getsid,
        pty::ptsname,
        termios::{
            InputModes, LocalModes, OptionalActions, OutputModes, QueueSelector, SpecialCodeIndex,
            Termios, tcdrain, tcflush, tcgetattr, tcgetsid, tcgetwinsize, tcsetattr,
        },
    };

    use super::{QUIET, Size, drop_until_quiet, unusable_settings};
    use crate::locks::LOOK_AGAIN;

    /// The terminal behind stdin. Until [`Self::start_input`], it does not show what people type. That would come between
    /// the question and its answer, and a script can make the terminal itself type by asking it something.
    pub struct Terminal {
        /// Not `io::stdin`, which can still hold what it read for the script.
        input: File,
        before: Termios,
    }

    impl Terminal {
        pub fn prepared() -> io::Result<Self> {
            let input = File::from(io::stdin().as_fd().try_clone_to_owned()?);
            // Before anything else, because this waits if neoc runs in the background of a shell. The settings are those
            // for the shell until neoc is in front.
            wait_until_shown()?;
            let before = tcgetattr(&input)?;
            if !is_usual(&before) {
                return Err(unusable_settings());
            }
            let mut silent = before.clone();
            // Without lines, so that `poll` sees each letter. Without signals, because Ctrl+C would leave the terminal
            // like this. It works again a moment later.
            silent.local_modes -= LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG;
            silent.special_codes[SpecialCodeIndex::VMIN] = 1;
            silent.special_codes[SpecialCodeIndex::VTIME] = 0;
            tcsetattr(&input, OptionalActions::Now, &silent)?;
            Ok(Self { input, before })
        }

        pub fn drop_input(&self) -> io::Result<()> {
            let drop_all = || Ok(tcflush(&self.input, QueueSelector::IFlush)?);
            drop_until_quiet(drop_all, || {
                let mut state = [PollFd::new(&self.input, PollFlags::IN)];
                poll(&mut state, Some(&QUIET.try_into().unwrap()))?;
                let found = state[0].revents();
                // Such as on macOS, which cannot wait for `/dev/tty`.
                if !(found - PollFlags::IN).is_empty() {
                    return Err(io::Error::other("the terminal does not say what is typed"));
                }
                Ok(!found.is_empty())
            })
        }

        /// Whether to undo what a script can have done with escape sequences. All terminals here are taken to obey them.
        pub fn wants_reset(&self) -> bool {
            true
        }

        /// From now on people see what they type again.
        pub fn start_input(&self) -> io::Result<()> {
            Ok(tcsetattr(
                &self.input,
                OptionalActions::Flush,
                &self.before,
            )?)
        }

        /// What was typed until Enter, or until people sent it without that. `None` if `must_end` says yes before that.
        pub fn read_line(&self, must_end: &dyn Fn() -> bool) -> io::Result<Option<String>> {
            // More than a terminal gives at once.
            let mut line = [0; 8192];
            // A read that has begun would take the answer to the next question if this one is given up. So it only begins once there is something.
            loop {
                let mut state = [PollFd::new(&self.input, PollFlags::IN)];
                match poll(&mut state, Some(&LOOK_AGAIN.try_into().unwrap())) {
                    Ok(0) | Err(Errno::INTR) if must_end() => return Ok(None),
                    Ok(0) | Err(Errno::INTR) => {}
                    // Only once, because a second read could wait: people can also send what they have typed without Enter.
                    Ok(_) => match (&self.input).read(&mut line) {
                        Ok(size) => {
                            let line = String::from_utf8_lossy(&line[..size]);
                            return Ok(Some(line.into_owned()));
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => return Err(error),
                    },
                    Err(error) => return Err(error.into()),
                }
            }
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

    impl Drop for Terminal {
        fn drop(&mut self) {
            let _ = tcsetattr(&self.input, OptionalActions::Now, &self.before);
        }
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
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
    };

    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_ECHO_INPUT,
        ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT,
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WRAP_AT_EOL_OUTPUT, FlushConsoleInputBuffer,
        GetConsoleMode, GetConsoleScreenBufferInfo, GetNumberOfConsoleInputEvents,
    };

    use super::{QUIET, Size, drop_until_quiet, unusable_settings};
    use crate::locks::LOOK_AGAIN;

    /// The console. It only shows what people type once somebody reads it. All programs in it share its modes, and those
    /// stay as they are if a key ends neoc. So neoc changes none.
    pub struct Terminal {
        /// Not `io::stdin`, which can still hold what it read for the script.
        input: File,
        output_mode: u32,
    }

    impl Terminal {
        pub fn prepared() -> io::Result<Self> {
            let input = File::from(io::stdin().as_handle().try_clone_to_owned()?);
            let output = output()?;
            let input_mode = mode(&input)?;
            let output_mode = mode(&output)?;
            let gives_lines = ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT;
            let shows_lines = ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT;
            let is_usual = input_mode & gives_lines == gives_lines
                && output_mode & shows_lines == shows_lines
                // With it, a new line does not start on the left.
                && output_mode & DISABLE_NEWLINE_AUTO_RETURN == 0;
            if !is_usual {
                return Err(unusable_settings());
            }
            Ok(Self { input, output_mode })
        }

        pub fn drop_input(&self) -> io::Result<()> {
            let handle = self.input.as_raw_handle();
            // SAFETY: the handle is open.
            let drop_all = || check(unsafe { FlushConsoleInputBuffer(handle) });
            drop_until_quiet(drop_all, || {
                thread::sleep(QUIET);
                let mut count = 0;
                // SAFETY: the handle is open, and the call only writes the number.
                check(unsafe { GetNumberOfConsoleInputEvents(handle, &mut count) })?;
                Ok(count > 0)
            })
        }

        /// If the console does not obey escape sequences, a script could change nothing with them, and it would show ours.
        pub fn wants_reset(&self) -> bool {
            self.output_mode & ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0
        }

        /// It already shows what people type, once somebody reads it.
        pub fn start_input(&self) -> io::Result<()> {
            Ok(())
        }

        /// What was typed until Enter or the end of the input. `None` if `must_end` says yes before that. Nothing ends a read that has begun, so
        /// after that this fails until somebody has pressed Enter: that read would take the answer.
        pub fn read_line(&self, must_end: &dyn Fn() -> bool) -> io::Result<Option<String>> {
            static IS_READING: AtomicBool = AtomicBool::new(false);

            let input = self.input.try_clone()?;
            if IS_READING.swap(true, Ordering::Relaxed) {
                return Err(io::Error::other(
                    "an earlier question still waits for its answer",
                ));
            }
            let (sender, line) = mpsc::channel();
            let reader = thread::Builder::new().spawn(move || {
                let line = read_line(&input);
                IS_READING.store(false, Ordering::Relaxed);
                // It fails if nobody waits for this any more.
                let _ = sender.send(line);
            });
            if let Err(error) = reader {
                IS_READING.store(false, Ordering::Relaxed);
                return Err(error);
            }
            loop {
                match line.recv_timeout(LOOK_AGAIN) {
                    Ok(line) => return line.map(Some),
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err(io::Error::other("the answer was lost"));
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) if must_end() => return Ok(None),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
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
        drop_until_quiet(drop_all, comes_more).unwrap();
        assert_eq!((dropped.get(), left.get()), (4, -1));
    }
}
