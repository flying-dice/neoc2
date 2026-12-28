//! The question at the terminal: whether a script may load a module. The script could have
//! written anything to the same terminal before. So the question looks the same however the script left the terminal, and
//! what was typed before it is no answer.

use std::io::{self, BufRead, BufReader, Write};

use luau_vm::flush_output;

use crate::{
    errors, stdio,
    terminal::{Terminal, output, size, wait_until_shown},
    warn,
};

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
    // Each of these again, for terminals such as that of tmux, which do not know the short way above.
    "\x1b[?6l\x1b[?69l\x1b[r", // The whole screen,
    "\x1b[4l\x1b[?7h",         // where text replaces what is there, and goes on in the next line.
    "\x1b[<99u\x1b[>4;0m",     // Keys that come as letters,
    "\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1004l\x1b[?2004l", // and nothing for the mouse or a paste.
    "\x1b[999;1H",                                             // Below all that is there.
    "\n\x1b[J",
);

/// Asks for the answer, behind the question.
const MARK: &str = "> ";

/// How many characters are shown of the line of a script, and of the path to it. A long one could push the rest off the screen.
const LONGEST_LINE: usize = 80;
const LONGEST_PATH: usize = 160;

enum Reply {
    Allow,
    Deny,
    /// With the note for the next try.
    AskAgain(&'static str),
}

/// Whether a script may load a module, for the rest of this run and however often it does.
pub struct Question<'a> {
    pub name: &'a str,
    /// Where a native module comes from.
    pub origin: Option<&'a str>,
    /// Where the script asks for it, such as `main.luau:3`. Can be empty.
    pub place: &'a str,
    /// What the script has there, if that is known.
    pub line: Option<&'a str>,
}

impl Question<'_> {
    /// Asks at the terminal of stdin and stderr. It is a no if that fails.
    pub fn ask(&self) -> bool {
        // A script that reads already would get the answer.
        let Some(_input) = stdio::reserve_input() else {
            warn("neoc cannot ask while the script reads what is typed");
            return false;
        };
        if lute::process::has_shared_input() {
            warn(
                "neoc cannot ask, because a program that the script has started could read the answer",
            );
            return false;
        }
        // What comes later could change what the question seems to say.
        if !stdio::finish_or_give_up() {
            return false;
        }
        flush_output();
        if !errors::finish_or_give_up() {
            return false;
        }
        let mut note = "";
        loop {
            match self.show_and_read(note) {
                Ok(Reply::Allow) => return true,
                Ok(Reply::Deny) => return false,
                // The whole question comes again, because each try moves it up on the screen.
                Ok(Reply::AskAgain(why)) => note = why,
                Err(error) => {
                    warn(format_args!("neoc could not ask: {error}"));
                    return false;
                }
            }
        }
    }

    /// The note is a line in front of the question.
    fn show_and_read(&self, note: &str) -> io::Result<Reply> {
        // Before anything is changed, shown or dropped.
        self.ensure_fits()?;
        let mut output = output()?;
        let terminal = Terminal::prepared()?;
        // What was typed until the question is there is dropped, and only then comes the mark that asks for an answer.
        terminal.drop_input()?;
        let start = if terminal.wants_reset() { RESET } else { "\n" };
        write!(output, "{start}{note}{}", self.text())?;
        wait_until_shown()?;
        terminal.drop_input()?;
        // Again, because somebody could have made the window smaller.
        self.ensure_fits()?;
        let input = terminal.start_input()?;
        write!(output, "{MARK}")?;
        Ok(match read_answer(BufReader::new(input))? {
            // Somebody can also change the size while neoc waits.
            Reply::Allow if !self.fits()? => {
                Reply::AskAgain("The window has changed, so this asks again.\n")
            }
            reply => reply,
        })
    }

    fn ensure_fits(&self) -> io::Result<()> {
        if self.fits()? {
            return Ok(());
        }
        Err(io::Error::other("the terminal is too small"))
    }

    /// Whether all that must be seen is on the screen. A terminal that does not say its size is large enough.
    fn fits(&self) -> io::Result<bool> {
        Ok(size()?.is_none_or(|size| self.rows_to_see(size.columns) <= size.rows))
    }

    /// Those of the last line, which has the name. For a native module, where it is from must be seen too, so all from there on.
    fn rows_to_see(&self, columns: usize) -> usize {
        let mut to_see = self.last_line() + MARK;
        if self.origin.is_some() {
            to_see = self.where_from() + &to_see;
        }
        // One more, because some terminals go on in the next line as soon as one is full.
        let rows = |line: &str| (line.len() + 1).div_ceil(columns);
        to_see.lines().map(rows).sum()
    }

    /// All but [`RESET`] in front of it and [`MARK`] behind it.
    fn text(&self) -> String {
        let first_line = format!("A script wants to load {}\n", visible(self.name));
        first_line + &self.where_from() + &self.last_line()
    }

    /// Lines that say where the module is from, and where the script asks for it.
    fn where_from(&self) -> String {
        let mut text = String::new();
        if let Some(origin) = self.origin {
            // All of it, also if that is long: the start says whose package it is.
            text += &format!("  from {}\n", visible(origin));
        }
        if !self.place.is_empty() {
            text += &format!("  at {}", visible_end(self.place));
            if let Some(line) = self.line {
                text += "   ";
                let mut line = visible_characters(line.trim());
                text.extend(line.by_ref().take(LONGEST_LINE));
                if line.next().is_some() {
                    text += "...";
                }
            }
            text.push('\n');
        }
        text
    }

    fn last_line(&self) -> String {
        format!("Allow {}? [n]o / allow [o]nce ", visible(self.name))
    }
}

/// Without the start of a long path. The end says more.
fn visible_end(path: &str) -> String {
    let path = visible(path);
    match path.len().checked_sub(LONGEST_PATH) {
        Some(left_out @ 1..) => format!("...{}", &path[left_out..]),
        _ => path,
    }
}

/// A script could write what a terminal obeys or does not show, and so make the question look like another one. So
/// only ASCII stays as it is. To a terminal that does not read UTF-8, a part of any other letter can be a command.
fn visible(text: &str) -> String {
    visible_characters(text).collect()
}

/// One after the other, because a script can have lines of any length.
fn visible_characters(text: &str) -> impl Iterator<Item = char> {
    text.chars().flat_map(|letter| {
        let is_plain = letter == ' ' || letter.is_ascii_graphic();
        let code = (!is_plain).then(|| letter.escape_unicode());
        is_plain
            .then_some(letter)
            .into_iter()
            .chain(code.into_iter().flatten())
    })
}

/// The end of the input is a no, also right behind an answer without a line ending.
fn read_answer(mut input: impl BufRead) -> io::Result<Reply> {
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if !answer.ends_with('\n') {
        return Ok(Reply::Deny);
    }
    Ok(match answer.trim().to_ascii_lowercase().as_str() {
        "" | "n" | "no" => Reply::Deny,
        "o" | "once" => Reply::Allow,
        _ => Reply::AskAgain("Please answer with one of the letters in brackets.\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_answer_allows() {
        let answer_to = |input: &[u8]| read_answer(input).unwrap();
        for no in ["", "\n", "n\n", "NO\n", "o", "yes"] {
            assert!(matches!(answer_to(no.as_bytes()), Reply::Deny), "{no:?}");
        }
        assert!(matches!(answer_to(b"Once\n"), Reply::Allow));
        assert!(matches!(answer_to(b"yes\no\n"), Reply::AskAgain(_)));
    }

    #[test]
    fn a_long_place_and_line_are_shortened() {
        let question = Question {
            name: "@lute/fs",
            origin: None,
            place: &format!("{}/pears.luau:2", "/p".repeat(500)),
            line: Some(&"p".repeat(500)),
        };
        let text = question.text();
        assert!(text.contains("/pears.luau:2   ppp"), "{text}");
        assert!(text.len() < 400, "{text}");
    }

    #[test]
    fn a_question_must_show_where_a_native_module_is_from() {
        let mut question = Question {
            name: "pears",
            origin: Some("pears/native.luau"),
            place: "main.luau:1",
            line: None,
        };
        // The lines from `  from` on have 24, 16 and 35 characters, and the cursor comes behind each.
        assert_eq!(question.rows_to_see(80), 3);
        assert_eq!(question.rows_to_see(24), 5);
        question.origin = None;
        assert_eq!(question.rows_to_see(80), 1);
        assert_eq!(question.rows_to_see(35), 2);
    }

    #[test]
    fn a_long_origin_is_shown_with_its_start() {
        let origin = format!("example/{0}@v1.2.0/{0}/native.luau", "p".repeat(100));
        let question = Question {
            name: "pears",
            origin: Some(&origin),
            place: "",
            line: None,
        };
        assert!(question.text().contains(&origin));
        assert_eq!(question.rows_to_see(80), 4);
    }

    #[test]
    fn nobody_can_change_how_a_question_looks() {
        let odd = "a\u{1b}[2J\rb\u{61c}é";
        let question = Question {
            name: odd,
            origin: Some(odd),
            place: odd,
            line: Some(odd),
        };
        let text = question.text();
        let is_plain = |letter: char| letter == '\n' || letter == ' ' || letter.is_ascii_graphic();
        assert!(text.chars().all(is_plain), "{text}");
        assert_eq!(
            text.matches("a\\u{1b}[2J\\u{d}b\\u{61c}\\u{e9}").count(),
            5,
            "{text}"
        );
    }
}
