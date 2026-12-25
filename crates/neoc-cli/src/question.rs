//! The questions at the terminal: whether a script may load a module, or what a project lists. The script could have
//! written anything to the same terminal before. So the question looks the same however the script left the terminal, and
//! what was typed before it is no answer.

use std::{
    fs::File,
    io::{self, BufRead, BufReader, Write},
    path::Path,
};

use luau_vm::flush_output;

/// Ends what the script may have begun, undoes how text looks and where it goes, and starts on a clear line. All below
/// is cleared too, because the script can have written something there and gone back up.
const RESET: &str = concat!(
    "\x1b\\",             // The end of a longer sequence, such as a title for the window.
    "\x1b<",              // No VT52, in which all below would mean something else.
    "\x1b[!p\x1b[?2026l", // The whole screen again, a visible cursor, and nothing held back.
    "\x1b[0m",            // No color, and nothing hidden.
    "\x1b(B\x0f",         // The usual characters.
    "\x1b]R\x1b\\",       // The usual colors of the palette on the Linux console,
    "\x1b]104\x1b\\",     // and elsewhere,
    "\x1b]110\x1b\\",     // of text,
    "\x1b]111\x1b\\",     // and behind it.
    "\n\x1b[J",
);

/// How many characters are shown of the line of a script, and of a path. A long one could push the rest off the screen.
const LONGEST_LINE: usize = 80;
const LONGEST_PATH: usize = 160;

#[derive(Debug, PartialEq)]
pub enum Answer {
    No,
    /// For the rest of this run, however often a script loads the module.
    Once,
    /// The same, and it is written to a file for later runs.
    Always,
}

pub enum Question<'a> {
    /// Whether a script may load this one.
    Module {
        name: &'a str,
        /// Where the script asks for it, such as `main.luau:3`. Can be empty.
        place: &'a str,
        /// What the script has there, if that is known.
        line: Option<&'a str>,
        /// Where the answer "always" is kept.
        file: &'a Path,
    },
    /// Whether what a project's file lists counts.
    ProjectFile {
        path: &'a Path,
        names: &'a [String],
        /// Where the answer "always" is kept.
        store: &'a Path,
    },
}

impl Question<'_> {
    /// Asks on stderr and reads from stdin, which must both be a terminal. It is a no if that fails.
    pub fn ask(&self) -> Answer {
        flush_output();
        self.show_and_read().unwrap_or(Answer::No)
    }

    fn show_and_read(&self) -> io::Result<Answer> {
        let _obeying = ObeyingTerminal::new()?;
        write!(io::stderr(), "{}", self.text())?;
        // What was typed until now is dropped, and only then comes the mark that asks for an answer.
        wait_until_shown()?;
        let input = terminal_without_typed_input()?;
        write!(io::stderr(), "> ")?;
        Ok(read_answer(&mut BufReader::new(input), &mut io::stderr()))
    }

    /// All but the mark behind it.
    fn text(&self) -> String {
        let (text, what, file) = match *self {
            Self::Module {
                name,
                place,
                line,
                file,
            } => {
                let name = visible(name);
                let mut text = format!("A script wants to load {name}\n");
                if !place.is_empty() {
                    text += &format!("  at {}", visible_path(Path::new(place)));
                    if let Some(line) = line {
                        text += &format!("   {:.LONGEST_LINE$}", visible(line.trim()));
                    }
                    text.push('\n');
                }
                (text, name, file)
            }
            Self::ProjectFile { path, names, store } => {
                let mut text = format!("{} asks for:\n", visible_path(path));
                for name in names {
                    text += &format!("  {}\n", visible(name));
                }
                let what = format!("these {} for all that runs", names.len());
                (text, what, store)
            }
        };
        let file = visible_path(file);
        let answers = format!("[n]o / allow [o]nce / allow [a]lways (writes {file})");
        format!("{RESET}{text}Allow {what}? {answers} ")
    }
}

/// Without the start of a long path. The end says more.
fn visible_path(path: &Path) -> String {
    let path = visible(&path.to_string_lossy());
    match path.len().checked_sub(LONGEST_PATH) {
        Some(left_out @ 1..) => format!("...{}", &path[left_out..]),
        _ => path,
    }
}

/// While this is there, the terminal obeys what [`RESET`] has. Others than that of Windows always do.
struct ObeyingTerminal {
    #[cfg(windows)]
    mode_before: u32,
}

#[cfg(unix)]
impl ObeyingTerminal {
    fn new() -> io::Result<Self> {
        Ok(Self {})
    }
}

#[cfg(windows)]
mod console {
    use std::{io, os::windows::io::AsRawHandle};

    use windows_sys::Win32::System::Console::{
        ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, SetConsoleMode,
    };

    use super::ObeyingTerminal;

    impl ObeyingTerminal {
        pub(super) fn new() -> io::Result<Self> {
            let mut mode_before = 0;
            // SAFETY: the handle is open, and the call only writes the mode.
            if unsafe { GetConsoleMode(io::stderr().as_raw_handle(), &mut mode_before) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let result = Self { mode_before };
            let obeys = ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
            result.set_mode(mode_before | obeys)?;
            Ok(result)
        }

        fn set_mode(&self, mode: u32) -> io::Result<()> {
            // SAFETY: the handle is open.
            let is_done = unsafe { SetConsoleMode(io::stderr().as_raw_handle(), mode) };
            if is_done == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    impl Drop for ObeyingTerminal {
        fn drop(&mut self) {
            let _ = self.set_mode(self.mode_before);
        }
    }
}

/// Returns once the terminal has all that was written. It can hold that back, such as after Ctrl+S.
#[cfg(unix)]
fn wait_until_shown() -> io::Result<()> {
    Ok(rustix::termios::tcdrain(io::stderr())?)
}

/// On Windows, writing itself waits for that.
#[cfg(windows)]
fn wait_until_shown() -> io::Result<()> {
    Ok(())
}

/// What people type from now on. Not through `io::stdin`, which can still hold what it read for the script.
///
/// Of a large paste, the terminal only holds the start, and the rest comes once there is room again. So this waits
/// until nothing more comes. It fails if that takes too long.
#[cfg(unix)]
fn terminal_without_typed_input() -> io::Result<File> {
    use std::os::fd::AsFd;

    use rustix::{
        event::{PollFd, PollFlags, Timespec, poll},
        termios::{QueueSelector, tcflush},
    };

    const QUIET: Timespec = Timespec {
        tv_sec: 0,
        tv_nsec: 50_000_000,
    };

    let terminal = io::stdin().as_fd().try_clone_to_owned()?;
    for _ in 0..1000 {
        tcflush(&terminal, QueueSelector::IFlush)?;
        let mut state = [PollFd::new(&terminal, PollFlags::IN)];
        poll(&mut state, Some(&QUIET))?;
        if !state[0].revents().contains(PollFlags::IN) {
            // Poll does not say if there is a line without its end.
            tcflush(&terminal, QueueSelector::IFlush)?;
            return Ok(terminal.into());
        }
    }
    Err(io::Error::other("the terminal does not stop to send"))
}

/// Here the terminal holds all of a paste.
#[cfg(windows)]
fn terminal_without_typed_input() -> io::Result<File> {
    use std::os::windows::io::{AsHandle, AsRawHandle};

    use windows_sys::Win32::System::Console::FlushConsoleInputBuffer;

    let terminal = io::stdin().as_handle().try_clone_to_owned()?;
    // SAFETY: the handle is open.
    let is_done = unsafe { FlushConsoleInputBuffer(terminal.as_raw_handle()) };
    if is_done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(terminal.into())
}

/// A script could write what a terminal obeys or does not show, and so make the question look like another one. So
/// only ASCII stays as it is. To a terminal that does not read UTF-8, a part of any other letter can be a command.
fn visible(text: &str) -> String {
    let show = |letter: char| {
        if letter == ' ' || letter.is_ascii_graphic() {
            letter.to_string()
        } else {
            letter.escape_unicode().to_string()
        }
    };
    text.chars().map(show).collect()
}

/// Asks again for what is no answer. The end of the input is a no, also right behind an answer without a line ending.
fn read_answer(input: &mut impl BufRead, output: &mut impl Write) -> Answer {
    loop {
        let _ = output.flush();
        let mut answer = String::new();
        if input.read_line(&mut answer).is_err() || !answer.ends_with('\n') {
            return Answer::No;
        }
        match answer.trim().to_ascii_lowercase().as_str() {
            "" | "n" | "no" => return Answer::No,
            "o" | "once" => return Answer::Once,
            "a" | "always" => return Answer::Always,
            _ => {
                let _ = write!(output, "Please answer n, o or a > ");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer_to(input: &str) -> Answer {
        read_answer(&mut input.as_bytes(), &mut Vec::new())
    }

    #[test]
    fn only_a_clear_answer_allows() {
        for no in ["", "\n", "n\n", "NO\n", "yes\n", "y\n\n", "a", "yes\no"] {
            assert_eq!(answer_to(no), Answer::No, "{no:?}");
        }
        assert_eq!(answer_to("o\n"), Answer::Once);
        assert_eq!(answer_to("yes\nOnce\n"), Answer::Once);
        assert_eq!(answer_to("always\n"), Answer::Always);
    }

    #[test]
    fn a_question_with_long_names_and_paths_fits_on_a_screen() {
        let long_path = format!("{}/pears/neoc.json", "/\u{e9}".repeat(500));
        let names = vec!["p".repeat(100); 8];
        let question = Question::ProjectFile {
            path: Path::new(&long_path),
            names: &names,
            store: Path::new(&long_path),
        };
        let text = question.text();
        let lines = text.strip_prefix(RESET).unwrap().lines();
        let rows: usize = lines.map(|line| line.len().div_ceil(80)).sum();
        assert!(rows < 24, "{rows}: {text}");
        assert!(text.contains("/pears/neoc.json asks for:"), "{text}");
        assert!(text.contains("Allow these 8 "), "{text}");
    }

    #[test]
    fn nobody_can_change_how_a_question_looks() {
        let odd = "a\u{1b}[2J\rb\u{61c}é";
        let questions = [
            Question::Module {
                name: odd,
                place: odd,
                line: Some(odd),
                file: Path::new(odd),
            },
            Question::ProjectFile {
                path: Path::new(odd),
                names: &[odd.to_owned()],
                store: Path::new(odd),
            },
        ];
        for question in questions {
            let text = question.text();
            let text = text.strip_prefix(RESET).unwrap();
            let is_plain =
                |letter: char| letter == '\n' || letter == ' ' || letter.is_ascii_graphic();
            assert!(text.chars().all(is_plain), "{text}");
            assert!(text.contains("a\\u{1b}[2J\\u{d}b\\u{61c}\\u{e9}"), "{text}");
        }
    }
}
