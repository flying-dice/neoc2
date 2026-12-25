//! The question at the terminal whether a script may load a module. The script could have written anything to the same
//! terminal before. So the question looks the same however the script left the terminal, and what was typed before it is
//! no answer.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    path::Path,
};

use luau_vm::flush_output;

/// Ends what the script may have begun, such as a title for the window, and undoes how text looks and where it goes:
/// hidden, in other colors or characters, or only in a part of the screen. Then it starts a new line, and clears it and
/// all below, where the script can have written something and gone back up.
const RESET: &str =
    "\x1b\\\x1b[!p\x1b[0m\x1b(B\x0f\x1b]104\x1b\\\x1b]110\x1b\\\x1b]111\x1b\\\n\x1b[J";

/// How many characters of the line of a script are shown. A long one could push the rest away.
const LONGEST_LINE: usize = 80;

#[derive(Debug, PartialEq)]
pub enum Answer {
    No,
    Once,
    Always,
}

pub struct Question<'a> {
    pub module: &'a str,
    /// Where the script asks for it, such as `main.luau:3`. Can be empty.
    pub place: &'a str,
    /// Where the answer "always" is kept.
    pub file: &'a Path,
}

impl Question<'_> {
    /// Asks on stderr and reads from stdin, which must both be a terminal. It is a no if that fails.
    pub fn ask(&self) -> Answer {
        flush_output();
        let asked = write!(io::stderr(), "{}", self.text());
        let input = asked.and_then(|()| terminal_without_typed_input());
        input.map_or(Answer::No, |input| {
            read_answer(&mut BufReader::new(input), &mut io::stderr())
        })
    }

    fn text(&self) -> String {
        let Self {
            module,
            place,
            file,
        } = self;
        let mut text = format!("{RESET}\u{26a0} neoc wants to load {module}\n");
        if !place.is_empty() {
            text += &format!("  at {}", visible(place));
            if let Some(line) = line_at(place) {
                let line: String = line.trim().chars().take(LONGEST_LINE).collect();
                text += &format!("   {}", visible(&line));
            }
            text.push('\n');
        }
        let file = visible(&file.to_string_lossy());
        let answers = format!("[n]o / allow [o]nce / allow [a]lways (writes {file})");
        text + &format!("Allow {module}? {answers} \u{203a} ")
    }
}

/// What people type from now on. Not through `io::stdin`, which can still hold what it read for the script.
#[cfg(unix)]
fn terminal_without_typed_input() -> io::Result<File> {
    use std::os::fd::AsFd;

    use rustix::termios::{QueueSelector, tcflush};

    let terminal = io::stdin().as_fd().try_clone_to_owned()?;
    tcflush(&terminal, QueueSelector::IFlush)?;
    Ok(terminal.into())
}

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

/// The line of the script, if the place is one in a file on the disk.
fn line_at(place: &str) -> Option<String> {
    let (file, line) = place.rsplit_once(':')?;
    // A file of the library. A project can have a folder with such a name, but `FilesAndLibrary` names it `./@std`.
    if file.starts_with('@') {
        return None;
    }
    let source = fs::read_to_string(file).ok()?;
    let index = line.parse::<usize>().ok()?.checked_sub(1)?;
    source.lines().nth(index).map(str::to_owned)
}

/// A script could write what a terminal obeys or does not show, and so make the question look like another one. So
/// only spaces, visible ASCII characters, and the letters and digits of any script stay as they are.
fn visible(text: &str) -> String {
    let show = |letter: char| {
        if letter == ' ' || letter.is_ascii_graphic() || letter.is_alphanumeric() {
            letter.to_string()
        } else {
            letter.escape_unicode().to_string()
        }
    };
    text.chars().map(show).collect()
}

/// Asks again for what is no answer. The end of the input is a no.
fn read_answer(input: &mut impl BufRead, output: &mut impl Write) -> Answer {
    loop {
        let _ = output.flush();
        let mut answer = String::new();
        if !input.read_line(&mut answer).is_ok_and(|size| size > 0) {
            return Answer::No;
        }
        match answer.trim().to_ascii_lowercase().as_str() {
            "" | "n" | "no" => return Answer::No,
            "o" | "once" => return Answer::Once,
            "a" | "always" => return Answer::Always,
            _ => {
                let _ = write!(output, "Please answer n, o or a \u{203a} ");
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
        for no in ["", "\n", "n\n", "NO\n", "yes\n", "y\n\n"] {
            assert_eq!(answer_to(no), Answer::No, "{no:?}");
        }
        assert_eq!(answer_to("o\n"), Answer::Once);
        assert_eq!(answer_to("yes\nOnce\n"), Answer::Once);
        assert_eq!(answer_to("always\n"), Answer::Always);
    }

    #[test]
    fn a_script_cannot_change_how_the_question_looks() {
        let question = Question {
            module: "@lute/fs",
            place: "a\u{1b}[2J\rb\u{61c}é.luau:3",
            file: Path::new("neoc.json"),
        };
        let text = question.text();
        let text = text.strip_prefix(RESET).unwrap();
        assert!(!text.contains(['\u{1b}', '\r', '\u{61c}']), "{text}");
        assert!(
            text.contains("a\\u{1b}[2J\\u{d}b\\u{61c}é.luau:3"),
            "{text}"
        );
    }
}
