//! The questions at the terminal: whether a script may load a module, or what a project lists. The script could have
//! written anything to the same terminal before. So the question looks the same however the script left the terminal, and
//! what was typed before it is no answer.

use std::{
    io::{self, BufRead, BufReader, Write},
    path::Path,
};

use luau_vm::flush_output;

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

const NO_ANSWER: &str = "Please answer with one of the letters in brackets.\n";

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

enum Reply {
    Answer(Answer),
    /// With the note for the next try.
    AskAgain(&'static str),
}

pub enum Question<'a> {
    /// Whether a script may load this one.
    Module {
        name: &'a str,
        /// Where the script asks for it, such as `main.luau:3`. Can be empty.
        place: &'a str,
        /// What the script has there, if that is known.
        line: Option<&'a str>,
        /// The project's file, to which the answer "always" adds the module. `None` if there is no place to accept it.
        project_file: Option<&'a Path>,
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
    /// How many of the names in the project's file can be in one question, so that all of it is on the screen: at least
    /// one, and only that if the terminal does not say its size.
    pub fn most_names(path: &Path, names: &[String], store: &Path) -> usize {
        let Some(size) = size() else {
            return 1;
        };
        // One row stays free, for the line that `RESET` starts.
        let fits_below = |count: &usize| {
            let names = &names[..*count];
            Question::ProjectFile { path, names, store }.rows(size.columns) < size.rows
        };
        (2..=names.len()).take_while(fits_below).last().unwrap_or(1)
    }

    fn rows(&self, columns: usize) -> usize {
        rows(&self.text(), columns)
    }

    /// Asks at the terminal of stdin and stderr. It is a no if that fails.
    pub fn ask(&self) -> Answer {
        flush_output();
        let mut note = "";
        loop {
            match self.show_and_read(note) {
                Ok(Reply::Answer(answer)) => return answer,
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
        let text = note.to_owned() + &self.text();
        let mut output = output()?;
        let terminal = Terminal::silenced()?;
        // What was typed until the question is there is dropped, and only then comes the mark that asks for an answer.
        terminal.drop_input()?;
        write!(output, "{RESET}{text}")?;
        wait_until_shown()?;
        terminal.drop_input()?;
        // Only now, because somebody could have made the window smaller.
        if !self.fits(&text) {
            return Err(io::Error::other("the terminal is too small"));
        }
        let input = terminal.into_input()?;
        write!(output, "{MARK}")?;
        let answer = read_answer(&mut BufReader::new(input))?;
        Ok(match answer {
            Some(Answer::No) => Reply::Answer(Answer::No),
            Some(Answer::Always) if self.written_by_always().is_none() => {
                Reply::AskAgain(NO_ANSWER)
            }
            // Somebody can also change the size while neoc waits.
            Some(_) if !self.fits(&text) => {
                Reply::AskAgain("The window has changed, so this asks again.\n")
            }
            Some(answer) => Reply::Answer(answer),
            None => Reply::AskAgain(NO_ANSWER),
        })
    }

    /// The file that the answer "always" goes to, if there is that answer.
    fn written_by_always(&self) -> Option<&Path> {
        match *self {
            Self::Module { project_file, .. } => project_file,
            Self::ProjectFile { store, .. } => Some(store),
        }
    }

    /// Whether all names are on the screen. If there is only one, the last line has it, and a terminal that does not say
    /// its size is large enough for that.
    fn fits(&self, text: &str) -> bool {
        let size = size();
        match self {
            Self::ProjectFile { names, .. } if names.len() > 1 => {
                size.is_some_and(|size| rows(text, size.columns) <= size.rows)
            }
            _ => size.is_none_or(|size| {
                rows(text.lines().last().unwrap_or_default(), size.columns) <= size.rows
            }),
        }
    }

    /// All but [`RESET`] in front of it and [`MARK`] behind it.
    fn text(&self) -> String {
        let (mut text, what) = match *self {
            Self::Module {
                name, place, line, ..
            } => {
                let name = visible(name);
                let mut text = format!("A script wants to load {name}\n");
                if !place.is_empty() {
                    text += &format!("  at {}", visible_path(Path::new(place)));
                    if let Some(line) = line {
                        text += "   ";
                        let mut line = visible_characters(line.trim());
                        text.extend(line.by_ref().take(LONGEST_LINE));
                        if line.next().is_some() {
                            text += "...";
                        }
                    }
                    text.push('\n');
                }
                (text, name)
            }
            Self::ProjectFile { path, names, .. } => {
                let mut text = format!("{} asks for:\n", visible_path(path));
                for name in names {
                    text += &format!("  {}\n", visible(name));
                }
                let what = match names {
                    [name] => visible(name),
                    _ => format!("these {}", names.len()),
                };
                (text, what + " for all that runs")
            }
        };
        let mut answers = "[n]o / allow [o]nce".to_owned();
        if let Some(file) = self.written_by_always() {
            text += &format!("(allow always writes {})\n", visible_path(file));
            answers += " / allow [a]lways";
        }
        format!("{text}Allow {what}? {answers} ")
    }
}

/// How many rows the text takes on the screen, with the mark behind it.
fn rows(text: &str, columns: usize) -> usize {
    let text = text.to_owned() + MARK;
    let rows = text.lines().map(|line| line.len().div_ceil(columns).max(1));
    rows.sum()
}

/// Without the start of a long path. The end says more.
fn visible_path(path: &Path) -> String {
    let path = visible(&path.to_string_lossy());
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

/// `None` if the line is not one of the answers. The end of the input is a no, also right behind an answer without a line ending.
fn read_answer(input: &mut impl BufRead) -> io::Result<Option<Answer>> {
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if !answer.ends_with('\n') {
        return Ok(Some(Answer::No));
    }
    Ok(match answer.trim().to_ascii_lowercase().as_str() {
        "" | "n" | "no" => Some(Answer::No),
        "o" | "once" => Some(Answer::Once),
        "a" | "always" => Some(Answer::Always),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_answer_allows() {
        let answer_to = |mut input: &[u8]| read_answer(&mut input).unwrap();
        for no in ["", "\n", "n\n", "NO\n", "a", "yes"] {
            assert_eq!(answer_to(no.as_bytes()), Some(Answer::No), "{no:?}");
        }
        assert_eq!(answer_to(b"Once\n"), Some(Answer::Once));
        assert_eq!(answer_to(b"always\n"), Some(Answer::Always));
        assert_eq!(answer_to(b"yes\no\n"), None);
    }

    #[test]
    fn always_is_only_offered_if_it_can_be_kept() {
        let text_with = |project_file| {
            let question = Question::Module {
                name: "pears",
                place: "",
                line: None,
                project_file,
            };
            question.text()
        };
        assert!(text_with(Some(Path::new("neoc.json"))).contains("[a]lways"));
        assert!(!text_with(None).contains("always"));
    }

    #[test]
    fn long_names_and_paths_take_more_rows_but_not_without_end() {
        let long_path = format!("{}/pears/neoc.json", "/\u{e9}".repeat(500));
        let question = |names| Question::ProjectFile {
            path: Path::new(&long_path),
            names,
            store: Path::new(&long_path),
        };
        let names = vec!["p".repeat(100); 8];
        let text = question(&names).text();
        assert!(text.contains("/pears/neoc.json asks for:"), "{text}");
        assert!(text.contains("Allow these 8 "), "{text}");
        // Three for each path, two for each name, and one for the answers.
        assert_eq!(question(&names).rows(80), 23, "{text}");
        let text = question(&names[..1]).text();
        assert!(text.lines().last().unwrap().starts_with("Allow ppp"));
    }

    #[test]
    fn nobody_can_change_how_a_question_looks() {
        let odd = "a\u{1b}[2J\rb\u{61c}é";
        let questions = [
            Question::Module {
                name: odd,
                place: odd,
                line: Some(odd),
                project_file: Some(Path::new(odd)),
            },
            Question::ProjectFile {
                path: Path::new(odd),
                names: &[odd.to_owned()],
                store: Path::new(odd),
            },
        ];
        for question in questions {
            let text = question.text();
            let is_plain =
                |letter: char| letter == '\n' || letter == ' ' || letter.is_ascii_graphic();
            assert!(text.chars().all(is_plain), "{text}");
            assert!(text.contains("a\\u{1b}[2J\\u{d}b\\u{61c}\\u{e9}"), "{text}");
        }
    }
}
