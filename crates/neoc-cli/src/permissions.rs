//! Which modules the scripts may load. Whoever runs `neoc` says it: with `--allow`, in `NEOC_ALLOW`, or as an answer at
//! the terminal, also about what the `neoc.json` of the project lists.

use std::{
    borrow::Cow,
    cell::{LazyCell, RefCell},
    collections::BTreeSet,
    env,
    io::{self, IsTerminal, Write},
    path::Path,
};

use luau_vm::{Module, Permissions};

use crate::{
    arguments::{Arguments, names_in},
    files::modules_of_lute,
    project_file::{self, ProjectFile},
    question::{Answer, Question},
    sources::Sources,
    trust,
};

/// The same names as for `--allow`. A program that a script starts gets it too, unlike the flag.
const VARIABLE: &str = "NEOC_ALLOW";

/// The modules of `@rust/std` that only calculate, and so need no permission. To add one, look at what each of its
/// functions calls, and at the methods of the values that it returns: a script can call those without this module. A test
/// shows the functions that a new Rust adds.
const ONLY_CALCULATE: [&str; 8] = [
    "any",
    "cmp",
    "convert",
    "hint",
    "mem",
    "primitive",
    "str",
    "string",
];

/// With the longest names, and paths as a question shortens them, all of it is on a screen of 80 by 24. No terminal
/// starts smaller. On a smaller one the question still says how many they are.
const MOST_IN_ONE_QUESTION: usize = 8;

pub struct Grants {
    everything: bool,
    /// Set if somebody can answer at a terminal.
    sources_to_show: Option<Sources>,
    file: ProjectFile,
    allowed: RefCell<Vec<String>>,
    /// What `neoc.json` lists and nobody has accepted.
    not_accepted: Vec<String>,
    /// Those that got a no at the terminal, so that a script cannot repeat the question until it gets a yes.
    refused: RefCell<Vec<String>>,
}

impl Grants {
    /// Fails for a name with an `@` that no module has, and for one that no native module can have.
    pub fn new(arguments: &Arguments, modules: &[Module]) -> Result<Self, String> {
        let file = ProjectFile::find()?;
        let variable = env::var_os(VARIABLE).unwrap_or_default();
        let variable: Vec<_> = names_in(&variable.to_string_lossy()).collect();
        let known = LazyCell::new(|| names_with_prefix(modules));
        for (place, names) in [
            ("--allow", &arguments.allowed[..]),
            (VARIABLE, &variable),
            (project_file::NAME, file.allowed()),
        ] {
            check_names(names, &known).map_err(|problem| format!("{place}: {problem}"))?;
        }
        let can_ask = arguments.can_ask && io::stdin().is_terminal() && io::stderr().is_terminal();
        let mut grants = Self {
            everything: arguments.allows_everything,
            sources_to_show: can_ask.then(Sources::default),
            allowed: [&arguments.allowed[..], &variable].concat().into(),
            not_accepted: Vec::new(),
            refused: RefCell::default(),
            file,
        };
        grants.add_project_file()?;
        Ok(grants)
    }

    /// Whoever wrote the project does not decide what its scripts get. So what its file lists only counts once the
    /// person who runs it has accepted it.
    fn add_project_file(&mut self) -> Result<(), String> {
        // A set, so that a name that is there twice is asked about once.
        let listed: BTreeSet<_> = self.file.allowed().iter().cloned().collect();
        let mut pending: Vec<_> = listed.into_iter().collect();
        pending.retain(|name| !self.is_allowed(name));
        if pending.is_empty() {
            return Ok(());
        }
        // Without a place for answers, none was ever given.
        let Ok(store) = trust::store() else {
            self.not_accepted = pending;
            return Ok(());
        };
        if let Ok(path) = self.file.full_path() {
            let accepted = trust::accepted_from(&store, path)?;
            let is_accepted =
                |name: &mut String| accepted.iter().any(|accepted| covers(accepted, name));
            let allowed = self.allowed.get_mut();
            allowed.extend(pending.extract_if(.., is_accepted));
        }
        loop {
            // An answer can cover what comes later, as `@rust/std` does for `@rust/std/fs`.
            pending.retain(|name| !self.is_allowed(name));
            if pending.is_empty() {
                return Ok(());
            }
            let count = pending.len().min(MOST_IN_ONE_QUESTION);
            let names: Vec<_> = pending.drain(..count).collect();
            let list = if self.ask_about_project_file(&names, &store) {
                self.allowed.get_mut()
            } else {
                &mut self.not_accepted
            };
            list.extend(names);
        }
    }

    /// Whether these names from the project's file count.
    fn ask_about_project_file(&self, names: &[String], store: &Path) -> bool {
        if !self.can_ask() {
            return false;
        }
        let full_path = self.file.full_path();
        let question = Question::ProjectFile {
            path: full_path.as_deref().unwrap_or(self.file.path()),
            names,
            store,
        };
        let answer = question.ask();
        if answer == Answer::Always {
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            warn_if_not_kept(full_path.and_then(|path| trust::accept(store, path, &names)));
        }
        answer != Answer::No
    }

    /// Adds the module to the project's file, and accepts it there.
    fn always_allow(&self, module: &str) -> Result<(), String> {
        let store = trust::store()?;
        self.file.add(module)?;
        trust::accept(&store, self.file.full_path()?, &[module])
    }

    fn refusal_for(&self, module: &str) -> String {
        let mut refusal = format!(
            "permission denied for module `{module}`. To allow it, run neoc with --allow {module}, or allow everything \
             with -A"
        );
        if self.not_accepted.iter().any(|name| covers(name, module)) {
            let path = self.file.path().display();
            refusal += &format!(
                ". {path} asks for it, but that only counts once you accept it at a terminal"
            );
        }
        refusal
    }

    fn can_ask(&self) -> bool {
        self.sources_to_show.is_some()
    }

    /// Where to add what is loaded, if a question can show it.
    pub fn sources_to_show(&self) -> Option<Sources> {
        self.sources_to_show.clone()
    }
}

fn warn_if_not_kept(result: Result<(), String>) {
    if let Err(problem) = result {
        let _ = writeln!(
            io::stderr(),
            "warning: {problem}. This counts for this run only."
        );
    }
}

/// All the names with an `@` that people can allow, in order.
fn names_with_prefix(modules: &[Module]) -> Vec<String> {
    let mut names = modules_of_lute();
    let of_rust = modules.iter().flat_map(Module::names_to_allow);
    names.extend(of_rust.filter(|name| lute_module_for(name).is_none()));
    names.sort();
    names.dedup();
    names
}

/// Native modules are not looked for, but have names like those of repositories. A longer one, or one with spaces, could
/// push the names around it out of a question.
fn check_native_name(name: &str) -> Result<(), String> {
    const LONGEST: usize = 100;
    let is_allowed = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
    if name.is_empty() || name.len() > LONGEST || !name.chars().all(is_allowed) {
        return Err(format!("`{}` is no name of a module", name.escape_debug()));
    }
    Ok(())
}

/// `known` is only made for a name with an `@`.
fn check_names(
    names: &[String],
    known: &LazyCell<Vec<String>, impl FnOnce() -> Vec<String>>,
) -> Result<(), String> {
    names.iter().try_for_each(|name| {
        if name.starts_with('@') {
            check_name_with_prefix(name, known)
        } else {
            check_native_name(name)
        }
    })
}

fn check_name_with_prefix(name: &str, known: &[String]) -> Result<(), String> {
    if known.iter().any(|known| known == name) {
        return Ok(());
    }
    let known = known.join(", ");
    Err(format!(
        "there is no module `{}` to allow, only: {known}",
        name.escape_debug()
    ))
}

/// The module of Lute's library that is made of this one of Rust. Its permission is for both, so that this one is no way
/// around it. `None` for a module that has a permission of its own.
fn lute_module_for(module: &str) -> Option<String> {
    match module.strip_prefix("@rust/lute") {
        Some(inside) => Some(format!("@lute{inside}")),
        None => (module == "@neoc/program").then(|| "@lute/process".to_owned()),
    }
}

/// The name by which people allow this module.
fn name_to_allow(module: &str) -> Cow<'_, str> {
    lute_module_for(module).map_or(module.into(), Cow::Owned)
}

fn only_calculates(module: &str) -> bool {
    let in_std = module.strip_prefix("@rust/std/");
    in_std.is_some_and(|name| ONLY_CALCULATE.contains(&name))
}

/// `@rust/std` brings `@rust/std/fs`, but not the other way around.
fn covers(allowed: &str, module: &str) -> bool {
    let rest = module.strip_prefix(allowed);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Permissions for Grants {
    fn is_allowed(&self, module: &str) -> bool {
        let module = &*name_to_allow(module);
        let is_named = || {
            let allowed = self.allowed.borrow();
            allowed.iter().any(|name| covers(name, module))
        };
        self.everything || only_calculates(module) || is_named()
    }

    fn ask(&self, module: &str, place: &str) -> Result<(), String> {
        let module = &*name_to_allow(module);
        let was_refused = self.refused.borrow().iter().any(|name| name == module);
        if let Some(sources) = self.sources_to_show.as_ref().filter(|_| !was_refused) {
            let line = sources.line_at(place);
            let question = Question::Module {
                name: module,
                place,
                line: line.as_deref(),
                file: self.file.path(),
            };
            let answer = question.ask();
            if answer != Answer::No {
                self.allowed.borrow_mut().push(module.to_owned());
                if answer == Answer::Always {
                    warn_if_not_kept(self.always_allow(module));
                }
                return Ok(());
            }
            self.refused.borrow_mut().push(module.to_owned());
        }
        Err(self.refusal_for(module))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_covers_only_what_is_inside_it() {
        assert!(covers("@rust/std", "@rust/std/fs"));
        assert!(covers("@rust/std/fs", "@rust/std/fs"));
        assert!(!covers("@rust/std/fs", "@rust/std"));
        assert!(!covers("@rust/std", "@rust/stdio"));
    }

    #[test]
    fn a_native_module_is_named_like_a_repository() {
        for name in ["pears", "Pears-2_x.luau", &"p".repeat(100)] {
            assert!(check_native_name(name).is_ok(), "{name}");
        }
        for name in ["", "a b", "a/b", "p\u{e9}ars", "a\n", &"p".repeat(101)] {
            assert!(check_native_name(name).is_err(), "{name}");
        }
    }
}
