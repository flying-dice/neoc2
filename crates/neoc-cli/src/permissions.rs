//! Which modules the scripts may load. Whoever runs `neoc` says it: with `--allow`, in `NEOC_ALLOW`, in the `neoc.json`
//! of the project, or as an answer at the terminal.

use std::{
    borrow::Cow,
    cell::{LazyCell, RefCell},
    env,
    io::{self, IsTerminal, Write},
};

use luau_vm::{Module, Permissions};

use crate::{
    arguments::{Arguments, names_in},
    files::modules_of_lute,
    project_file::{self, ProjectFile},
    question::{Answer, Question, Sources},
};

/// The same names as for `--allow`. A program that a script starts gets it too, unlike the flag.
const VARIABLE: &str = "NEOC_ALLOW";

pub struct Grants {
    everything: bool,
    /// Set if somebody can answer at a terminal.
    sources_to_show: Option<Sources>,
    file: ProjectFile,
    allowed: RefCell<Vec<String>>,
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
        let places = [
            ("--allow", &arguments.allowed[..]),
            (VARIABLE, &variable),
            (project_file::NAME, file.allowed()),
        ];
        let known = LazyCell::new(|| names_with_prefix(modules));
        for (place, names) in places {
            for name in names {
                check_name(name, &known).map_err(|problem| format!("{place}: {problem}"))?;
            }
        }
        let allowed = places.map(|(_, names)| names).concat();
        let can_ask = arguments.can_ask && io::stdin().is_terminal() && io::stderr().is_terminal();
        Ok(Self {
            everything: arguments.allows_everything,
            sources_to_show: can_ask.then(Sources::default),
            allowed: allowed.into(),
            refused: RefCell::default(),
            file,
        })
    }

    /// Where to add what is loaded, if a question can show it.
    pub fn sources_to_show(&self) -> Option<Sources> {
        self.sources_to_show.clone()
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

/// All the names with an `@` that people can allow, in order.
fn names_with_prefix(modules: &[Module]) -> Vec<String> {
    let mut names = modules_of_lute();
    let of_rust = modules.iter().flat_map(Module::names_to_allow);
    names.extend(of_rust.filter(|name| behind_lute(name).is_none()));
    names.sort();
    names.dedup();
    names
}

/// `known` is only read for a name with an `@`.
fn check_name(
    name: &str,
    known: &LazyCell<Vec<String>, impl FnOnce() -> Vec<String>>,
) -> Result<(), String> {
    if name.is_empty() {
        return Err("the name of a module is missing".into());
    }
    // A native module, which can have any other name.
    if !name.starts_with('@') {
        return Ok(());
    }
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
        self.everything || is_named()
    }

    fn ask(&self, module: &str, place: &str) -> Result<(), String> {
        let module = &*name_to_allow(module);
        let was_refused = self.refused.borrow().iter().any(|name| name == module);
        if let Some(sources) = self.sources_to_show.as_ref().filter(|_| !was_refused) {
            let line = sources.line_at(place);
            let question = Question {
                module,
                place,
                line: line.as_deref(),
                file: self.file.path(),
            };
            let answer = question.ask();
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
