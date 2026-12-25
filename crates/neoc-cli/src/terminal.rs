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
        io,
        os::{fd::AsFd, unix::fs::FileTypeExt},
    };

    use rustix::{
        event::{PollFd, PollFlags, poll},
        fs::fstat,
        process::getsid,
        pty::ptsname,
        termios::{
            InputModes, LocalModes, OptionalActions, OutputModes, QueueSelector, SpecialCodeIndex,
            Termios, tcdrain, tcflush, tcgetattr, tcgetsid, tcgetwinsize, tcsetattr,
        },
    };

    use super::{QUIET, Size, drop_until_quiet, unusable_settings};

    /// The terminal behind stdin. Until [`Self::start_input`], it does not show what people type. That would come between the
    /// question and its answer, and a script can make the terminal itself type by asking it something.
    pub struct Terminal {
        /// Not `io::stdin`, which can still hold what it read for the script.
        input: File,
        before: Termios,
    }

    impl Terminal {
        pub fn silenced() -> io::Result<Self> {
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

        /// From now on people see what they type again.
        pub fn start_input(&self) -> io::Result<File> {
            tcsetattr(&self.input, OptionalActions::Flush, &self.before)?;
            self.input.try_clone()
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

    pub fn size() -> Option<Size> {
        let size = tcgetwinsize(io::stderr()).ok()?;
        Size::new(size.ws_row.into(), size.ws_col.into())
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
        io,
        os::windows::io::{AsHandle, AsRawHandle},
        thread,
    };

    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT,
        ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WRAP_AT_EOL_OUTPUT,
        FlushConsoleInputBuffer, GetConsoleMode, GetConsoleScreenBufferInfo,
        GetNumberOfConsoleInputEvents, SetConsoleMode,
    };

    use super::{QUIET, Size, drop_until_quiet, unusable_settings};

    /// The console. Until [`Self::start_input`], it obeys escape sequences, which it does not always do. It only shows
    /// what people type once somebody reads it.
    pub struct Terminal {
        /// Not `io::stdin`, which can still hold what it read for the script.
        input: File,
        output: File,
        input_mode_before: u32,
        output_mode_before: u32,
    }

    impl Terminal {
        pub fn silenced() -> io::Result<Self> {
            let input = File::from(io::stdin().as_handle().try_clone_to_owned()?);
            let output = output()?;
            let input_mode_before = mode(&input)?;
            let output_mode_before = mode(&output)?;
            let usual = ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT;
            if input_mode_before & usual != usual {
                return Err(unusable_settings());
            }
            let result = Self {
                input,
                output,
                input_mode_before,
                output_mode_before,
            };
            // Ctrl+C would leave the console like this. It works again a moment later.
            set_mode(&result.input, input_mode_before & !ENABLE_PROCESSED_INPUT)?;
            // Without the one before, because that can have a new line that does not start on the left.
            let output_mode = ENABLE_PROCESSED_OUTPUT
                | ENABLE_WRAP_AT_EOL_OUTPUT
                | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
            set_mode(&result.output, output_mode)?;
            Ok(result)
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

        pub fn start_input(&self) -> io::Result<File> {
            self.restore()?;
            self.input.try_clone()
        }

        /// Both, also if one fails. The input comes last, because Ctrl+C works from then on.
        fn restore(&self) -> io::Result<()> {
            let output_result = set_mode(&self.output, self.output_mode_before);
            set_mode(&self.input, self.input_mode_before)?;
            output_result
        }
    }

    impl Drop for Terminal {
        fn drop(&mut self) {
            let _ = self.restore();
        }
    }

    fn mode(console: &File) -> io::Result<u32> {
        let mut mode = 0;
        // SAFETY: the handle is open, and the call only writes the mode.
        check(unsafe { GetConsoleMode(console.as_raw_handle(), &mut mode) })?;
        Ok(mode)
    }

    fn set_mode(console: &File, mode: u32) -> io::Result<()> {
        // SAFETY: the handle is open.
        check(unsafe { SetConsoleMode(console.as_raw_handle(), mode) })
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

    pub fn size() -> Option<Size> {
        let output = output().ok()?;
        let mut found = CONSOLE_SCREEN_BUFFER_INFO::default();
        // SAFETY: the handle is open, and the call only writes the size.
        check(unsafe { GetConsoleScreenBufferInfo(output.as_raw_handle(), &mut found) }).ok()?;
        let window = found.srWindow;
        let length = |first, last| usize::try_from(i32::from(last) - i32::from(first) + 1).ok();
        Size::new(
            length(window.Top, window.Bottom)?,
            length(window.Left, window.Right)?,
        )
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
