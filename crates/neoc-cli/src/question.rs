//! The question at the terminal: whether a script may load a module. The script could have
//! written anything to the same terminal before. So the question looks the same however the script left the terminal, and
//! what was typed before it is no answer.

use std::{
    io::{self, BufRead, BufReader, Write},
    path::Path,
};

use luau_vm::{FLUSH_LIMIT, flush_native_libraries, flush_output, has_shared_input, reserve_input};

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

/// Another program could read what is typed.
const SHARED_INPUT: &str =
    "neoc cannot ask, because a program that the script has started could read the answer";

/// Asks for the answer, behind the question.
const MARK: &str = "> ";

/// How many characters are shown of the line of a script, and of the path to it. A long one could push the rest off the screen.
const LONGEST_LINE: usize = 80;
const LONGEST_PATH: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    No,
    /// For the rest of this run.
    Once,
    /// For later runs too.
    Always,
}

enum Reply {
    Answered(Answer),
    /// With the note for the next try.
    AskAgain(&'static str),
}

/// Whether a script may load a module, however often it does.
pub struct Question<'a> {
    pub name: &'a str,
    /// Where a native module comes from.
    pub origin: Option<&'a str>,
    /// Where the script asks for it, such as `main.luau:3`. Can be empty.
    pub place: &'a str,
    /// What the script has there, if that is known.
    pub line: Option<&'a str>,
    /// What the answer is for: `name`, or what the project lists, which includes it.
    pub names: &'a [&'a str],
    /// The `neoc.json` that lists them, if there is one.
    pub list_file: Option<&'a Path>,
    /// What `always` would hold for. `None` if neoc cannot keep it.
    pub always_for: Option<String>,
}

impl Question<'_> {
    /// Asks at the terminal of stdin and stderr. It is a no if that fails.
    pub fn ask(&self) -> Answer {
        // A script that reads already would get the answer. A package can also have said that another program may.
        let Some(_input) = reserve_input() else {
            warn(if has_shared_input() {
                SHARED_INPUT
            } else {
                "neoc cannot ask while the script reads what is typed"
            });
            return Answer::No;
        };
        if lute::process::has_shared_input() {
            warn(SHARED_INPUT);
            return Answer::No;
        }
        // What comes later could change what the question seems to say.
        if !stdio::finish_or_give_up() {
            return Answer::No;
        }
        flush_output();
        if !flush_native_libraries(FLUSH_LIMIT) {
            warn(
                "neoc cannot ask, because a native module has not written out all that it has queued",
            );
            return Answer::No;
        }
        if !errors::finish_or_give_up() {
            return Answer::No;
        }
        let mut note = "";
        loop {
            match self.show_and_read(note) {
                Ok(Reply::Answered(answer)) => return answer,
                // The whole question comes again, because each try moves it up on the screen.
                Ok(Reply::AskAgain(why)) => note = why,
                Err(error) => {
                    warn(format_args!("neoc could not ask: {error}"));
                    return Answer::No;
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
        let reply = read_answer(BufReader::new(input), self.always_for.is_some())?;
        Ok(match reply {
            // Somebody can also change the size while neoc waits.
            Reply::Answered(Answer::Once | Answer::Always) if !self.fits()? => {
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

    /// Those of all but the first line: where the module is from, what else the answer is for, and what to answer.
    fn rows_to_see(&self, columns: usize) -> usize {
        let to_see = self.after_first_line() + MARK;
        // One more, because some terminals go on in the next line as soon as one is full.
        let rows = |line: &str| (line.len() + 1).div_ceil(columns);
        to_see.lines().map(rows).sum()
    }

    /// All but [`RESET`] in front of it and [`MARK`] behind it.
    fn text(&self) -> String {
        let first_line = format!("A script wants to load {}\n", visible(self.name));
        first_line + &self.after_first_line()
    }

    fn after_first_line(&self) -> String {
        self.where_from() + &self.what_for() + &self.last_line()
    }

    /// Lines for what else than the one module the answer is for, and how long `always` is.
    fn what_for(&self) -> String {
        let mut text = String::new();
        if let Some(file) = self.list_file
            && self.names != [self.name]
        {
            let names: Vec<_> = self.names.iter().map(|name| visible(name)).collect();
            let file = visible(&file.to_string_lossy());
            text += &format!("  {file} asks for: {}\n", names.join(", "));
        }
        if let Some(scope) = &self.always_for {
            // All of it, because it says whose scripts get the module.
            let scope = visible(scope);
            text += &format!("  always is for {scope}, now or later, until neoc --forget\n");
        }
        text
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
        let what = match self.names {
            [name] => visible(name),
            names => format!("these {}", names.len()),
        };
        let always = if self.always_for.is_some() {
            "/ allow [a]lways "
        } else {
            ""
        };
        format!("Allow {what}? [n]o / allow [o]nce {always}")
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
pub fn visible(text: &str) -> String {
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
fn read_answer(mut input: impl BufRead, offers_always: bool) -> io::Result<Reply> {
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if !answer.ends_with('\n') {
        return Ok(Reply::Answered(Answer::No));
    }
    Ok(match answer.trim().to_ascii_lowercase().as_str() {
        "" | "n" | "no" => Reply::Answered(Answer::No),
        "o" | "once" => Reply::Answered(Answer::Once),
        "a" | "always" if offers_always => Reply::Answered(Answer::Always),
        _ => Reply::AskAgain("Please answer with one of the letters in brackets.\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// About one module of neoc, which neoc can keep nothing for.
    fn question<'a>(name: &'a &'a str, place: &'a str, line: Option<&'a str>) -> Question<'a> {
        Question {
            name,
            origin: None,
            place,
            line,
            names: std::slice::from_ref(name),
            list_file: None,
            always_for: None,
        }
    }

    #[test]
    fn only_a_clear_answer_allows() {
        let answer_to = |input: &[u8], offers_always| read_answer(input, offers_always).unwrap();
        for no in ["", "\n", "n\n", "NO\n", "o", "a", "yes"] {
            let reply = answer_to(no.as_bytes(), true);
            assert!(matches!(reply, Reply::Answered(Answer::No)), "{no:?}");
        }
        let once = answer_to(b"Once\n", false);
        assert!(matches!(once, Reply::Answered(Answer::Once)));
        for always in ["a\n", "Always\n"] {
            let reply = answer_to(always.as_bytes(), true);
            assert!(matches!(reply, Reply::Answered(Answer::Always)));
            let reply = answer_to(always.as_bytes(), false);
            assert!(matches!(reply, Reply::AskAgain(_)));
        }
        assert!(matches!(answer_to(b"yes\no\n", true), Reply::AskAgain(_)));
    }

    #[test]
    fn a_long_place_and_line_are_shortened() {
        let place = format!("{}/pears.luau:2", "/p".repeat(500));
        let line = "p".repeat(500);
        let question = question(&"@lute/fs", &place, Some(&line));
        let text = question.text();
        assert!(text.contains("/pears.luau:2   ppp"), "{text}");
        assert!(text.len() < 400, "{text}");
    }

    #[test]
    fn all_but_the_first_line_must_be_seen() {
        let mut question = question(&"pears", "main.luau:1", None);
        question.origin = Some("pears/native.luau");
        // The lines behind the first have 24, 16 and 35 characters, and the cursor comes behind each.
        assert_eq!(question.rows_to_see(80), 3);
        assert_eq!(question.rows_to_see(24), 5);
        question.origin = None;
        assert_eq!(question.rows_to_see(80), 2);
        question.always_for = Some("whatever is in /shop".to_owned());
        assert_eq!(question.rows_to_see(80), 3);
    }

    #[test]
    fn a_question_about_a_list_names_all_of_it() {
        let mut question = question(&"@lute/fs", "", None);
        question.names = &["@lute/fs", "@lute/io"];
        question.list_file = Some(Path::new("/shop/neoc.json"));
        question.always_for = Some("whatever is in /shop".to_owned());
        let expected = "A script wants to load @lute/fs\n  /shop/neoc.json asks for: @lute/fs, @lute/io\n  \
            always is for whatever is in /shop, now or later, until neoc --forget\n\
            Allow these 2? [n]o / allow [o]nce / allow [a]lways ";
        assert_eq!(question.text(), expected);
        // Nothing is said about a list for the module alone.
        question.names = &["@lute/fs"];
        assert!(!question.text().contains("asks for"));
    }

    #[test]
    fn a_long_origin_is_shown_with_its_start() {
        let origin = format!("example/{0}@v1.2.0/{0}/native.luau", "p".repeat(100));
        let mut question = question(&"pears", "", None);
        question.origin = Some(&origin);
        assert!(question.text().contains(&origin));
        assert_eq!(question.rows_to_see(80), 4);
    }

    #[test]
    fn nobody_can_change_how_a_question_looks() {
        let odd = "a\u{1b}[2J\rb\u{61c}é";
        let names = [odd, "b"];
        let mut question = question(&odd, odd, Some(odd));
        question.origin = Some(odd);
        question.names = &names;
        question.list_file = Some(Path::new(odd));
        question.always_for = Some(odd.to_owned());
        let text = question.text();
        let is_plain = |letter: char| letter == '\n' || letter == ' ' || letter.is_ascii_graphic();
        assert!(text.chars().all(is_plain), "{text}");
        assert_eq!(
            text.matches("a\\u{1b}[2J\\u{d}b\\u{61c}\\u{e9}").count(),
            7,
            "{text}"
        );
    }
}
