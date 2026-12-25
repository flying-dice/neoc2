//! What a question needs of the terminal, which is a different system on Windows.

pub use system::{TerminalMode, input_from_now_on, size, wait_until_shown};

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
        os::fd::AsFd,
        time::{Duration, Instant},
    };

    use rustix::{
        event::{PollFd, PollFlags, Timespec, poll},
        termios::{QueueSelector, tcdrain, tcflush, tcgetwinsize},
    };

    use super::Size;

    /// Nothing to do here: we take it that each terminal obeys escape sequences.
    pub struct TerminalMode;

    impl TerminalMode {
        pub fn obeying() -> io::Result<Self> {
            Ok(Self)
        }
    }

    pub fn size() -> Option<Size> {
        let size = tcgetwinsize(io::stderr()).ok()?;
        Size::new(size.ws_row.into(), size.ws_col.into())
    }

    /// Returns once the terminal has all that was written. It can hold that back, such as after Ctrl+S.
    pub fn wait_until_shown() -> io::Result<()> {
        Ok(tcdrain(io::stderr())?)
    }

    /// What people type from now on. Not through `io::stdin`, which can still hold what it read for the script.
    ///
    /// Of a large paste, the terminal only holds the start, and the rest comes once there is room again. So this waits
    /// until nothing more comes. It fails if that takes too long.
    pub fn input_from_now_on() -> io::Result<File> {
        const QUIET: Timespec = Timespec {
            tv_sec: 0,
            tv_nsec: 50_000_000,
        };
        const LONGEST: Duration = Duration::from_secs(10);

        let start = Instant::now();
        let terminal = io::stdin().as_fd().try_clone_to_owned()?;
        while start.elapsed() < LONGEST {
            tcflush(&terminal, QueueSelector::IFlush)?;
            let mut state = [PollFd::new(&terminal, PollFlags::IN)];
            poll(&mut state, Some(&QUIET))?;
            if !state[0].revents().contains(PollFlags::IN) {
                // `poll` does not say if there is a line without its end.
                tcflush(&terminal, QueueSelector::IFlush)?;
                return Ok(terminal.into());
            }
        }
        Err(io::Error::other("the terminal does not stop sending"))
    }
}

#[cfg(windows)]
mod system {
    use std::{
        fs::File,
        io,
        os::windows::io::{AsHandle, AsRawHandle},
    };

    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        FlushConsoleInputBuffer, GetConsoleMode, GetConsoleScreenBufferInfo, SetConsoleMode,
    };

    use super::Size;

    /// While this is there, the console obeys escape sequences, which it does not always do.
    pub struct TerminalMode {
        before: u32,
    }

    impl TerminalMode {
        pub fn obeying() -> io::Result<Self> {
            let mut before = 0;
            // SAFETY: the handle is open, and the call only writes the mode.
            check(unsafe { GetConsoleMode(io::stderr().as_raw_handle(), &mut before) })?;
            let result = Self { before };
            set_mode(before | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING)?;
            Ok(result)
        }
    }

    impl Drop for TerminalMode {
        fn drop(&mut self) {
            let _ = set_mode(self.before);
        }
    }

    fn set_mode(mode: u32) -> io::Result<()> {
        // SAFETY: the handle is open.
        check(unsafe { SetConsoleMode(io::stderr().as_raw_handle(), mode) })
    }

    fn check(is_done: i32) -> io::Result<()> {
        if is_done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn size() -> Option<Size> {
        let mut found = CONSOLE_SCREEN_BUFFER_INFO::default();
        // SAFETY: the handle is open, and the call only writes the size.
        check(unsafe { GetConsoleScreenBufferInfo(io::stderr().as_raw_handle(), &mut found) })
            .ok()?;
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

    /// What people type from now on. Not through `io::stdin`, which can still hold what it read for the script. The
    /// console holds all of a paste, so the rest of one cannot come later.
    pub fn input_from_now_on() -> io::Result<File> {
        let terminal = io::stdin().as_handle().try_clone_to_owned()?;
        // SAFETY: the handle is open.
        check(unsafe { FlushConsoleInputBuffer(terminal.as_raw_handle()) })?;
        Ok(terminal.into())
    }
}
