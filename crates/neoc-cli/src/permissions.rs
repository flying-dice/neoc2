//! Which modules the scripts may load. Whoever runs `neoc` says it: with `--allow`, in `NEOC_ALLOW`, or as an answer at
//! the terminal, also about what the `neoc.json` of the project lists.

use std::{
    borrow::Cow,
    cell::{LazyCell, RefCell},
    collections::BTreeSet,
    env,
    path::Path,
};

use luau_vm::{Module, Permissions};

use crate::{
    arguments::{Arguments, names_in},
    files::modules_of_lute,
    project_file::{self, ProjectFile},
    question::{Answer, Question},
    sources::Sources,
    terminal, trust, warn,
};

/// The same names as for `--allow`. A program that a script starts gets it too, unlike the flag.
const VARIABLE: &str = "NEOC_ALLOW";

/// The modules that reach nothing outside of the script, and so need no permission. To add one, look at what each of its
/// functions calls, and at the methods of the values that it returns: a script can call those without this module. A test
/// shows the functions that a new Rust adds.
const REACH_NOTHING: [&str; 9] = [
    "@lute/task",
    "@rust/std/any",
    "@rust/std/cmp",
    "@rust/std/convert",
    "@rust/std/hint",
    "@rust/std/mem",
    "@rust/std/primitive",
    "@rust/std/str",
    "@rust/std/string",
];

pub struct Grants {
    everything: bool,
    /// Set if somebody can answer at a terminal.
    sources_to_show: Option<Sources>,
    file: ProjectFile,
    allowed: RefCell<BTreeSet<String>>,
    /// What `neoc.json` lists and nobody has accepted.
    not_accepted: BTreeSet<String>,
    /// Those that got a no at the terminal, so that a script cannot repeat the question until it gets a yes.
    refused: RefCell<BTreeSet<String>>,
}

impl Grants {
    /// Fails for a name with an `@` that no module has, and for one that no native module can have.
    pub fn new(arguments: &Arguments, modules: &[Module]) -> Result<Self, String> {
        let file = ProjectFile::find()?;
        let variable = env::var_os(VARIABLE).unwrap_or_default();
        let variable: Vec<_> = names_in(&variable.to_string_lossy()).collect();
        let known = LazyCell::new(|| builtin_names(modules));
        // The names of the modules are only made for a name with an `@`.
        let check = |name: &String| match name.strip_prefix('@') {
            Some(_) => check_builtin_name(name, &known),
            None => check_native_name(name),
        };
        for (place, names) in [
            ("--allow", &arguments.allowed[..]),
            (VARIABLE, &variable),
            (project_file::NAME, file.listed()),
        ] {
            let result = names.iter().try_for_each(check);
            result.map_err(|problem| format!("{place}: {problem}"))?;
        }
        let can_ask = arguments.can_ask && terminal::can_prompt();
        let mut grants = Self {
            everything: arguments.allows_everything,
            sources_to_show: can_ask.then(Sources::new),
            allowed: RefCell::new(arguments.allowed.iter().cloned().chain(variable).collect()),
            not_accepted: BTreeSet::new(),
            refused: RefCell::default(),
            file,
        };
        grants.add_project_file()?;
        Ok(grants)
    }

    /// Whoever wrote the project does not decide what its scripts get. So what its file lists only counts once the
    /// person who runs it has accepted it.
    fn add_project_file(&mut self) -> Result<(), String> {
        let mut pending = self.file.listed().to_vec();
        pending.sort_unstable();
        pending.dedup();
        pending.retain(|name| !self.is_allowed(name));
        if pending.is_empty() {
            return Ok(());
        }
        // Without a place for answers, none was ever given.
        let Ok(store) = trust::store() else {
            self.not_accepted = pending.into_iter().collect();
            return Ok(());
        };
        if let Ok(path) = self.file.full_path() {
            let accepted = trust::accepted_from(&store, path)?;
            let is_accepted = |name: &mut String| is_covered(name, &accepted);
            let allowed = self.allowed.get_mut();
            allowed.extend(pending.extract_if(.., is_accepted));
        }
        if self.can_ask() {
            self.ask_about_pending(&mut pending, &store);
        }
        self.not_accepted = pending.into_iter().collect();
        Ok(())
    }

    /// Leaves those that nobody accepted. After a no, the rest is not asked about either, but only when a script loads
    /// one.
    fn ask_about_pending(&mut self, pending: &mut Vec<String>, store: &Path) {
        while !pending.is_empty() {
            let path = self.file.shown_path();
            let count = Question::most_names(path, pending, store);
            if !self.ask_about_project_file(&pending[..count], store) {
                return;
            }
            self.allowed.get_mut().extend(pending.drain(..count));
            // An answer can cover what comes later, as `@rust/std` does for `@rust/std/fs`.
            pending.retain(|name| !self.is_allowed(name));
        }
    }

    /// Whether these names from the project's file count.
    fn ask_about_project_file(&self, names: &[String], store: &Path) -> bool {
        let path = self.file.shown_path();
        let answer = Question::ProjectFile { path, names, store }.ask();
        if answer == Answer::Always {
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            let full_path = self.file.full_path();
            warn_if_not_kept(full_path.and_then(|path| trust::accept(store, path, &names)));
        }
        answer != Answer::No
    }

    /// Adds the module to the project's file, and accepts it there.
    fn always_allow(&self, module: &str) -> Result<(), String> {
        let store = trust::store()?;
        let path = self.file.full_path()?;
        trust::prepare_store(&store, path)?;
        self.file.add(module)?;
        // Last, so that nothing counts later if something above fails.
        trust::accept(&store, path, &[module])
    }

    fn refusal_for(&self, module: &str) -> String {
        let mut refusal = format!(
            "permission denied for module `{module}`. To allow it, run neoc with --allow {module}, or allow everything \
             with -A"
        );
        if self.is_listed_but_not_accepted(module) {
            let path = self.file.shown_path().display();
            let why_not = match trust::store() {
                Ok(_) => "that only counts once you accept it at a terminal".to_owned(),
                Err(problem) => format!("that does not count, because {problem}"),
            };
            refusal += &format!(". {path} asks for it, but {why_not}");
        }
        refusal
    }

    /// Whether the project's file lists the module, or one that it is inside of, and nobody accepted that.
    fn is_listed_but_not_accepted(&self, module: &str) -> bool {
        is_covered(module, &self.not_accepted)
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
        warn(format_args!("{problem}. This counts for this run only."));
    }
}

/// All the names with an `@` that people can allow, in order.
fn builtin_names(modules: &[Module]) -> Vec<String> {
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

fn check_builtin_name(name: &str, known: &[String]) -> Result<(), String> {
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
    match module {
        "@neoc/program" => Some("@lute/process".to_owned()),
        "@neoc/task" => Some("@lute/task".to_owned()),
        _ => Some(format!("@lute{}", module.strip_prefix("@rust/lute")?)),
    }
}

/// The name by which people allow this module.
fn name_to_allow(module: &str) -> Cow<'_, str> {
    lute_module_for(module).map_or(module.into(), Cow::Owned)
}

fn is_covered(module: &str, names: &BTreeSet<String>) -> bool {
    names_that_cover(module).any(|name| names.contains(name))
}

/// The module itself, and those that it is inside of: `@rust/std` brings `@rust/std/fs`, but not the other way around.
fn names_that_cover(module: &str) -> impl Iterator<Item = &str> {
    let around = module.match_indices('/').map(|(end, _)| &module[..end]);
    around.chain([module])
}

impl Permissions for Grants {
    fn is_allowed(&self, module: &str) -> bool {
        let module = &*name_to_allow(module);
        self.everything
            || REACH_NOTHING.contains(&module)
            || is_covered(module, &self.allowed.borrow())
    }

    fn ask(&self, module: &str, place: &str) -> Result<(), String> {
        let module = &*name_to_allow(module);
        if self.refused.borrow().contains(module) {
            return Err(self.refusal_for(module));
        }
        if let Some(sources) = &self.sources_to_show {
            let line = sources.line_at(place);
            let question = Question::Module {
                name: module,
                place,
                line: line.as_deref(),
                project_file: trust::store().is_ok().then(|| self.file.shown_path()),
            };
            let answer = question.ask();
            if answer != Answer::No {
                self.allowed.borrow_mut().insert(module.to_owned());
                if answer == Answer::Always {
                    warn_if_not_kept(self.always_allow(module));
                }
                return Ok(());
            }
            self.refused.borrow_mut().insert(module.to_owned());
        }
        Err(self.refusal_for(module))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_covers_only_what_is_inside_it() {
        let names = BTreeSet::from(["@rust/std".to_owned()]);
        for module in ["@rust/std", "@rust/std/fs", "@rust/std/os/unix"] {
            assert!(is_covered(module, &names), "{module}");
        }
        for module in ["@rust", "@rust/stdio", "@lute/fs"] {
            assert!(!is_covered(module, &names), "{module}");
        }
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
