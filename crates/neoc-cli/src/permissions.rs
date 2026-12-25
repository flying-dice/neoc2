//! Which modules the scripts may load. Whoever runs `neoc` says it: with `--allow`, in `NEOC_ALLOW`, or as an answer at
//! the terminal, also about what the `neoc.json` of the project lists.

use std::{
    borrow::Cow,
    cell::{LazyCell, RefCell},
    env, fs,
    io::{self, IsTerminal, Write},
    path::Path,
};

use luau_vm::{Module, Permissions};

use crate::{
    arguments::{Arguments, names_in},
    files::modules_of_lute,
    project_file::{self, ProjectFile},
    question::{Answer, Question, Sources},
    trust,
};

/// The same names as for `--allow`. A program that a script starts gets it too, unlike the flag.
const VARIABLE: &str = "NEOC_ALLOW";

/// The modules of `@rust/std` that only calculate, and so need no permission. To add one, look at what each of its
/// functions calls. A test shows those that a new Rust adds.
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
    /// Fails for a name with an `@` that no module has. Any other is taken for the name of a native module, and not
    /// checked.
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
            // The others are for native modules, which can have any name without an `@`.
            for name in names.iter().filter(|name| name.starts_with('@')) {
                check_name(name, &known).map_err(|problem| format!("{place}: {problem}"))?;
            }
            if names.iter().any(String::is_empty) {
                return Err(format!("{place}: the name of a module is missing"));
            }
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
        let listed = self.file.allowed().iter();
        let mut others: Vec<_> = listed
            .filter(|name| !self.is_allowed(name))
            .cloned()
            .collect();
        if others.is_empty() {
            return Ok(());
        }
        // Without a place for answers, none was ever given.
        if let Ok(store) = trust::store() {
            let accepted = trust::accepted_from(&store, self.file.path())?;
            let is_accepted =
                |name: &String| accepted.iter().any(|accepted| covers(accepted, name));
            let allowed = self.allowed.get_mut();
            allowed.extend(others.extract_if(.., |name| is_accepted(name)));
            if self.ask_about_project_file(&others, &store) {
                self.allowed.get_mut().append(&mut others);
            }
        }
        self.not_accepted = others;
        Ok(())
    }

    /// Whether these names from the project's file count.
    fn ask_about_project_file(&self, names: &[String], store: &Path) -> bool {
        if names.is_empty() || self.sources_to_show.is_none() {
            return false;
        }
        let path = fs::canonicalize(self.file.path());
        let question = Question::ProjectFile {
            path: path.as_deref().unwrap_or(self.file.path()),
            names,
            file: store,
        };
        let answer = question.ask();
        if answer == Answer::Always {
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            warn_if_not_kept(trust::accept(store, self.file.path(), &names));
        }
        answer != Answer::No
    }

    /// Adds the module to the project's file, and accepts it there.
    fn always_allow(&self, module: &str) -> Result<(), String> {
        let store = trust::store()?;
        self.file.add(module)?;
        trust::accept(&store, self.file.path(), &[module])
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
    names.extend(of_rust.filter(|name| behind_lute(name).is_none()));
    names.sort();
    names.dedup();
    names
}

fn check_name(name: &str, known: &[String]) -> Result<(), String> {
    if known.iter().any(|known| known == name) {
        return Ok(());
    }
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

/// The name by which people allow this module.
fn name_to_allow(module: &str) -> Cow<'_, str> {
    behind_lute(module).map_or(module.into(), Cow::Owned)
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
        Err(refusal)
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
}
