//! The question at the terminal: whether a script may load a module. The script could have
//! written anything to the same terminal before. So the question looks the same however the script left the terminal, and
//! what was typed before it is no answer.

use std::io::{self, Write};

use luau_vm::RunEnd;

use crate::{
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

/// How many characters are shown of the line of a script, and of a path. A long one could push the rest off the screen.
const LONGEST_LINE: usize = 80;
const LONGEST_PATH: usize = 160;

/// What came of a question.
pub enum Answer {
    Allow,
    Deny,
    /// The script had to end first, or an earlier question still reads. This says nothing about the module.
    Cancelled,
}

enum Reply {
    Final(Answer),
    /// With the note for the next try.
    AskAgain(&'static str),
}

/// Whether a script may load a module, for the rest of this run and however often it does.
pub struct Question<'a> {
    pub name: &'a str,
    /// Where the script asks for it, such as `main.luau:3`. Can be empty.
    pub place: &'a str,
    /// What the script has there, if that is known.
    pub line: Option<&'a str>,
}

impl Question<'_> {
    /// Asks at the terminal of stdin and stderr. It is a no if that fails. Gives up when `end` is over.
    pub fn ask(&self, end: &RunEnd) -> Answer {
        let answer = Terminal::open().and_then(|mut terminal| self.ask_at(&mut terminal, end));
        match answer {
            // Also if there is an answer: it came too late.
            _ if end.is_over() => Answer::Cancelled,
            Ok(answer) => answer,
            Err(error) => {
                warn(format_args!("neoc could not ask: {error}"));
                // Later it can be possible to ask.
                if error.kind() == io::ErrorKind::ResourceBusy {
                    Answer::Cancelled
                } else {
                    Answer::Deny
                }
            }
        }
    }

    fn ask_at(&self, terminal: &mut Terminal, end: &RunEnd) -> io::Result<Answer> {
        // `exit` ends the run first, and then waits for whoever holds the output. So after this look, it waits until the terminal is as before.
        if end.is_over() {
            return Ok(Answer::Cancelled);
        }
        let mut note = "";
        loop {
            match self.show_and_read(note, terminal, end)? {
                Reply::Final(answer) => return Ok(answer),
                // The whole question comes again, because each try moves it up on the screen.
                Reply::AskAgain(why) => note = why,
            }
        }
    }

    /// The note is a line in front of the question.
    fn show_and_read(
        &self,
        note: &str,
        terminal: &mut Terminal,
        end: &RunEnd,
    ) -> io::Result<Reply> {
        // Before anything is changed, shown or dropped.
        self.ensure_fits()?;
        let mut output = output()?;
        terminal.stop_input()?;
        // What was typed until the question is there is dropped, and only then comes the mark that asks for an answer.
        terminal.drop_input(end)?;
        let start = if terminal.wants_reset() { RESET } else { "\n" };
        write!(output, "{start}{note}{}", self.text())?;
        wait_until_shown()?;
        if let Err(error) = terminal.drop_input(end) {
            // What comes next starts on a line of its own.
            writeln!(output)?;
            return Err(error);
        }
        // Again, because somebody could have made the window smaller.
        self.ensure_fits()?;
        terminal.start_input()?;
        write!(output, "{MARK}")?;
        let Some(line) = terminal.read_line(end)? else {
            // What comes next starts on a line of its own.
            writeln!(output)?;
            return Ok(Reply::Final(Answer::Cancelled));
        };
        Ok(match reply_of(&line) {
            // Somebody can also change the size while neoc waits.
            Reply::Final(Answer::Allow) if !self.fits()? => {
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

    /// Whether the last line, which has the name, is on the screen. A terminal that does not say its size is large enough.
    fn fits(&self) -> io::Result<bool> {
        // One more, because some terminals go on in the next line as soon as one is full.
        let length = self.last_line().len() + MARK.len() + 1;
        Ok(size()?.is_none_or(|size| length <= size.rows * size.columns))
    }

    /// All but [`RESET`] in front of it and [`MARK`] behind it.
    fn text(&self) -> String {
        let mut text = format!("A script wants to load {}\n", visible(self.name));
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
        text + &self.last_line()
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
fn reply_of(line: &str) -> Reply {
    if !line.ends_with('\n') {
        return Reply::Final(Answer::Deny);
    }
    match line.trim().to_ascii_lowercase().as_str() {
        "" | "n" | "no" => Reply::Final(Answer::Deny),
        "o" | "once" => Reply::Final(Answer::Allow),
        _ => Reply::AskAgain("Please answer with one of the letters in brackets.\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_answer_allows() {
        for no in ["", "\n", "n\n", "NO\n", "o", "yes"] {
            assert!(matches!(reply_of(no), Reply::Final(Answer::Deny)), "{no:?}");
        }
        assert!(matches!(reply_of("Once\n"), Reply::Final(Answer::Allow)));
        assert!(matches!(reply_of("yes\n"), Reply::AskAgain(_)));
    }

    #[test]
    fn a_long_place_and_line_are_shortened() {
        let question = Question {
            name: "@lute/fs",
            place: &format!("{}/pears.luau:2", "/p".repeat(500)),
            line: Some(&"p".repeat(500)),
        };
        let text = question.text();
        assert!(text.contains("/pears.luau:2   ppp"), "{text}");
        assert!(text.len() < 400, "{text}");
    }

    #[test]
    fn nobody_can_change_how_a_question_looks() {
        let odd = "a\u{1b}[2J\rb\u{61c}é";
        let question = Question {
            name: odd,
            place: odd,
            line: Some(odd),
        };
        let text = question.text();
        let is_plain = |letter: char| letter == '\n' || letter == ' ' || letter.is_ascii_graphic();
        assert!(text.chars().all(is_plain), "{text}");
        assert_eq!(
            text.matches("a\\u{1b}[2J\\u{d}b\\u{61c}\\u{e9}").count(),
            4,
            "{text}"
        );
    }
}
