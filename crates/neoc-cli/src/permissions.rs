//! Which modules the scripts may load. Whoever runs `neoc` says it: with `--allow`, in `NEOC_ALLOW`, in the `neoc.json`
//! of the project, or as an answer at the terminal.

use std::{
    cell::RefCell,
    env, fs,
    io::{self, BufRead, IsTerminal, Write},
};

use luau_vm::{Module, Permissions, flush_output};

use crate::{
    arguments::{Arguments, names_in},
    files::modules_of_lute,
    project_file::{self, ProjectFile},
};

/// The same names as for `--allow`. A program that a script starts gets it too, unlike the flag.
const VARIABLE: &str = "NEOC_ALLOW";

pub struct Grants {
    everything: bool,
    can_ask: bool,
    file: ProjectFile,
    allowed: RefCell<Vec<String>>,
    refused: RefCell<Vec<String>>,
}

impl Grants {
    /// Fails for the name of a module that does not exist. That of a native module can be any, so it starts without `@`.
    pub fn new(arguments: &Arguments, modules: &[Module]) -> Result<Self, String> {
        let file = ProjectFile::find()?;
        let variable = env::var_os(VARIABLE).unwrap_or_default();
        let variable: Vec<_> = names_in(&variable.to_string_lossy()).collect();
        let places = [
            ("--allow", &arguments.allowed[..]),
            (VARIABLE, &variable),
            (project_file::NAME, file.allow()),
        ];
        for (place, names) in places {
            for name in names {
                check_name(name, modules).map_err(|problem| format!("{place}: {problem}"))?;
            }
        }
        let allowed = places.map(|(_, names)| names).concat();
        let can_ask = arguments.can_ask && io::stdin().is_terminal() && io::stderr().is_terminal();
        Ok(Self {
            everything: arguments.allows_everything,
            can_ask,
            allowed: allowed.into(),
            refused: RefCell::default(),
            file,
        })
    }

    fn remember(&self, module: &str) {
        if let Err(problem) = self.file.allow_always(module) {
            let _ = writeln!(
                io::stderr(),
                "warning: {problem}. {module} is allowed for this run only."
            );
        }
    }
}

fn check_name(name: &str, modules: &[Module]) -> Result<(), String> {
    if name.is_empty() {
        return Err("the name of a module is missing".into());
    }
    if !name.starts_with('@') {
        return Ok(());
    }
    let mut known = modules_of_lute();
    let of_rust = modules.iter().flat_map(Module::names_to_allow);
    known.extend(of_rust.filter(|name| behind_lute(name).is_none()));
    if known.iter().any(|known| known == name) {
        return Ok(());
    }
    known.sort();
    known.dedup();
    let known = known.join(", ");
    Err(format!(
        "there is no module `{name}` to allow, only: {known}"
    ))
}

/// The module of Lute's library that is made of this one of Rust. Its permission is for both, so that this one is no way
/// around it. `None` for a module that has a permission of its own.
fn behind_lute(module: &str) -> Option<String> {
    match module.strip_prefix("@rust/lute") {
        Some(inside) => Some(format!("@lute{inside}")),
        None => (module == "@neoc/program").then(|| "@lute/process".to_owned()),
    }
}

/// `@rust/std` brings `@rust/std/fs`, but not the other way around.
fn covers(allowed: &str, module: &str) -> bool {
    let rest = module.strip_prefix(allowed);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Permissions for Grants {
    fn is_allowed(&self, module: &str) -> bool {
        let behind = behind_lute(module);
        let module = behind.as_deref().unwrap_or(module);
        let is_named = || {
            let allowed = self.allowed.borrow();
            allowed.iter().any(|name| covers(name, module))
        };
        self.everything || is_named()
    }

    fn ask(&self, module: &str, place: &str) -> Result<(), String> {
        let behind = behind_lute(module);
        let module = behind.as_deref().unwrap_or(module);
        let was_refused = self.refused.borrow().iter().any(|name| name == module);
        if self.can_ask && !was_refused {
            // What the script has printed comes first.
            flush_output();
            let file = self.file.path().to_string_lossy();
            let question = question(module, place, &file);
            let answer = read_answer(&question, &mut io::stdin().lock(), &mut io::stderr());
            if answer != Answer::No {
                self.allowed.borrow_mut().push(module.to_owned());
                if answer == Answer::Always {
                    self.remember(module);
                }
                return Ok(());
            }
            self.refused.borrow_mut().push(module.to_owned());
        }
        Err(format!(
            "permission denied for module `{module}`. To allow it, run neoc with --allow {module}, add it to \"allow\" in \
             {}, or allow everything with -A",
            project_file::NAME
        ))
    }
}

#[derive(Debug, PartialEq)]
enum Answer {
    No,
    Once,
    Always,
}

/// How many characters the question shows of the line of a script.
const LONGEST_LINE: usize = 80;

fn question(module: &str, place: &str, file: &str) -> String {
    let mut question = format!("\u{26a0} neoc wants to load {module}\n");
    if !place.is_empty() {
        question += &format!("  at {}", visible(place));
        if let Some(line) = line_at(place) {
            // Not all of a long one, which could push the rest of the question away.
            let line: String = line.trim().chars().take(LONGEST_LINE).collect();
            question += &format!("   {}", visible(&line));
        }
        question.push('\n');
    }
    let file = visible(file);
    question
        + &format!("Allow {module}? [n]o / allow [o]nce / allow [a]lways (writes {file}) \u{203a} ")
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
/// only letters, digits and what is in ASCII stay as they are.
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
fn read_answer(question: &str, input: &mut impl BufRead, output: &mut impl Write) -> Answer {
    let mut question = question;
    loop {
        let _ = output.write_all(question.as_bytes());
        let _ = output.flush();
        let mut answer = String::new();
        if !input.read_line(&mut answer).is_ok_and(|size| size > 0) {
            return Answer::No;
        }
        match answer.trim().to_ascii_lowercase().as_str() {
            "" | "n" | "no" => return Answer::No,
            "o" | "once" => return Answer::Once,
            "a" | "always" => return Answer::Always,
            _ => question = "Please answer n, o or a \u{203a} ",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer_to(input: &str) -> Answer {
        read_answer("Allow?", &mut input.as_bytes(), &mut Vec::new())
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
        let shown = visible("a\u{1b}[2J\rb\u{61c}é");
        assert_eq!(shown, "a\\u{1b}[2J\\u{d}b\\u{61c}é");
    }

    #[test]
    fn a_name_covers_only_what_is_inside_it() {
        assert!(covers("@rust/std", "@rust/std/fs"));
        assert!(covers("@rust/std/fs", "@rust/std/fs"));
        assert!(!covers("@rust/std/fs", "@rust/std"));
        assert!(!covers("@rust/std", "@rust/stdio"));
    }
}
