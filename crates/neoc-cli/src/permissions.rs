//! Which modules the scripts may load. Whoever runs `neoc` says it: with `--allow`, in `NEOC_ALLOW`, or as an answer at
//! the terminal. neoc keeps the answer `always` for the project of the script.

use std::{
    cell::{LazyCell, RefCell},
    collections::BTreeSet,
    env, io,
    path::{Path, PathBuf},
    str,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use luau_vm::{Module, Permissions};
use neoc_disk::{NativeOrigins, StartDirectory};
use neoc_packages::allow_list;

use crate::{
    answers::{Answers, ToKeep},
    arguments::{Arguments, flag_to_allow, names_in},
    packages,
    project::{self, Scope},
    question::{Answer, Question, visible},
    sources::Sources,
    terminal, warn,
};

/// The same names as for `--allow`. A program that a script starts gets it too, unlike the flag.
const VARIABLE: &str = "NEOC_ALLOW";

/// The modules that reach nothing outside of the script, and so need no permission. To add one, look at what each of its
/// functions calls, and at the methods of the values that it returns: a script can call those without this module. A test
/// shows the functions that a new Rust adds.
const REACH_NOTHING: [&str; 8] = [
    "@rust/std/any",
    "@rust/std/cmp",
    "@rust/std/convert",
    "@rust/std/hint",
    "@rust/std/mem",
    "@rust/std/primitive",
    "@rust/std/str",
    "@rust/std/string",
];

/// What the scripts of one VM may load.
pub struct Grants {
    of_all_vms: SharedGrants,
    /// Set if somebody can answer at a terminal.
    sources_to_show: Option<Sources>,
    /// Those that got a no at the terminal, so that a script cannot repeat the question until it gets a yes. A no is for the
    /// name, also of a native module: else a script that can write files could make new package folders, and each would be a
    /// new source to ask about. What was accepted before still loads.
    refused: RefCell<BTreeSet<String>>,
}

/// What is the same in the VM of the script and in those that it creates.
#[derive(Clone)]
pub struct SharedGrants(Arc<Shared>);

struct Shared {
    everything: bool,
    allowed: Mutex<Allowed>,
    native_origins: NativeOrigins,
    /// Whether a script has created another VM, also if all other VMs have ended.
    has_created_vm: AtomicBool,
    /// What the project lists under `allow`, which counts only once it is accepted.
    listed: BTreeSet<String>,
    list_file: Option<PathBuf>,
    /// `None` if neoc can keep nothing for this script.
    answers: Option<(Scope, Answers)>,
}

/// What is allowed for this run. Answers that neoc has kept are not in here.
struct Allowed {
    /// Every module with one of these names: from `--allow` and `NEOC_ALLOW`, and neoc's own that got a yes at the terminal.
    names: BTreeSet<String>,
    /// Native modules that got a yes at the terminal, each as its name and [`NativeOrigins::source_of`] it.
    native: BTreeSet<(String, Vec<u8>)>,
}

impl SharedGrants {
    /// For a new VM. A script there cannot ask for more.
    pub fn for_other_vm(&self) -> Grants {
        self.0.has_created_vm.store(true, Ordering::Relaxed);
        Grants {
            of_all_vms: self.clone(),
            sources_to_show: None,
            refused: RefCell::default(),
        }
    }

    /// What the names of native modules mean.
    pub fn native_origins(&self) -> NativeOrigins {
        self.0.native_origins.clone()
    }

    fn allowed(&self) -> MutexGuard<'_, Allowed> {
        let allowed = self.0.allowed.lock();
        allowed.unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether an answer is for this module: one that an earlier run kept, or for a native one also one of this run. `origin`
    /// is for a native one.
    fn is_answered(&self, module: &str, origin: Option<&str>) -> bool {
        let answers = self.0.answers.as_ref().map(|(_, answers)| answers);
        let Some(origin) = origin else {
            return answers.is_some_and(|answers| {
                names_that_cover(module).any(|name| answers.has(name, None))
            });
        };
        let Some(source) = self.0.native_origins.source_of(module, origin) else {
            return false;
        };
        let native = (module.to_owned(), source);
        self.allowed().native.contains(&native)
            || answers.is_some_and(|answers| answers.has(module, Some(&native.1)))
    }

    /// Remembers a yes at the terminal for the rest of the run. `origin` is for a native module, which `modules` then is
    /// alone.
    fn allow_for_run(&self, modules: &[&str], origin: Option<&str>) {
        let names = modules.iter().map(|&module| module.to_owned());
        let Some(origin) = origin else {
            self.allowed().names.extend(names);
            return;
        };
        // Without one source to tell it by, only the load that asked gets it.
        let native = names.filter_map(|module| {
            let source = self.0.native_origins.source_of(&module, origin)?;
            Some((module, source))
        });
        self.allowed().native.extend(native);
    }

    /// Keeps the answer `always` for these modules. `origin` is for a native one.
    fn keep(&self, modules: &[&str], origin: Option<&str>) {
        let Some((scope, answers)) = &self.0.answers else {
            return;
        };
        let to_keep = modules.iter().map(|&module| {
            // Without its source, a native module must not pass for one of neoc's own.
            let source = origin.map(|origin| {
                let source = self.0.native_origins.source_of(module, origin);
                source.ok_or_else(|| io::Error::other("neoc cannot tell where it is from"))
            });
            let from = origin.map_or_else(String::new, |origin| format!(" from {origin}"));
            Ok(ToKeep {
                module,
                source: source.transpose()?,
                line: visible(&format!("{module}{from} for {}", scope.always_for())),
            })
        });
        let result = to_keep.collect::<io::Result<Vec<_>>>();
        if let Err(error) = result.and_then(|to_keep| answers.keep(&to_keep)) {
            let problem = "neoc could not keep this answer, so it counts for this run only";
            warn(format_args!("{problem}: {error}"));
        }
    }

    /// The scope, if `always` can be offered for this.
    fn scope_to_keep_in(&self, module: &str, origin: Option<&str>) -> Option<&Scope> {
        let (scope, _) = self.0.answers.as_ref()?;
        let knows_source = |origin| (self.0.native_origins.source_of(module, origin)).is_some();
        origin.is_none_or(knows_source).then_some(scope)
    }
}

/// The names in [`VARIABLE`].
pub fn allowed_in_environment() -> Vec<String> {
    let names = env::var_os(VARIABLE).unwrap_or_default();
    names_in(&names.to_string_lossy()).collect()
}

impl Grants {
    /// `in_environment` is from [`allowed_in_environment`]. Fails for a name with an `@` that no linked module has, and for one that no native module can have. `script` is the absolute
    /// path of the script, if the system says it.
    pub fn new(
        arguments: &Arguments,
        in_environment: Vec<String>,
        directory: &StartDirectory,
        script: Option<&Path>,
    ) -> Result<Self, String> {
        let known = LazyCell::new(builtin_names);
        // The names of the modules are only made for a name with an `@`.
        let check = |name: &String| match name.strip_prefix('@') {
            Some(_) => check_builtin_name(name, &known),
            None => check_native_name(name),
        };
        for (place, names) in [("--allow", &arguments.allowed), (VARIABLE, &in_environment)] {
            let result = names.iter().try_for_each(check);
            result.map_err(|problem| format!("{place}: {problem}"))?;
        }
        let can_ask = arguments.can_ask && !arguments.allows_everything && terminal::can_prompt();
        let allowed = arguments
            .allowed
            .iter()
            .cloned()
            .chain(in_environment)
            .collect();
        // With `-A` nothing is left that the project or an earlier answer could add.
        let scope = (!arguments.allows_everything)
            .then(|| project::scope_of(directory, script).ok())
            .flatten();
        let list_file = scope.as_ref().and_then(Scope::list_file);
        let listed = list_file
            .as_deref()
            .map_or_else(BTreeSet::new, |file| read_list(directory, file));
        let answers = scope.and_then(|scope| {
            let answers = Answers::of(&scope)?;
            Some((scope, answers))
        });
        Ok(Self {
            of_all_vms: SharedGrants(Arc::new(Shared {
                everything: arguments.allows_everything,
                allowed: Mutex::new(Allowed {
                    names: allowed,
                    native: BTreeSet::new(),
                }),
                native_origins: NativeOrigins::default(),
                has_created_vm: AtomicBool::new(false),
                listed,
                list_file,
                answers,
            })),
            sources_to_show: can_ask.then(Sources::new),
            refused: RefCell::default(),
        })
    }

    pub fn of_all_vms(&self) -> SharedGrants {
        self.of_all_vms.clone()
    }

    /// Where to add what is loaded, if a question can show it.
    pub fn sources_to_show(&self) -> Option<Sources> {
        self.sources_to_show.clone()
    }
}

/// What the project asks for. What neoc cannot use of it is a warning, and allows nothing.
fn read_list(directory: &StartDirectory, file: &Path) -> BTreeSet<String> {
    let known = LazyCell::new(builtin_names);
    let shown = visible(&file.to_string_lossy());
    let text = directory.read(file).map_err(|error| error.to_string());
    let names = text.and_then(|text| {
        let text = str::from_utf8(&text).map_err(|_| "it is not a text in UTF-8")?;
        allow_list::parse(text)
    });
    let names = names.unwrap_or_else(|problem| {
        warn(format_args!("{shown}: {problem}"));
        Vec::new()
    });
    let names = names.into_iter();
    let names = names.filter(|name| !REACH_NOTHING.contains(&name.as_str()));
    names
        .filter(|name| {
            let checked = match name.strip_prefix('@') {
                Some(_) => check_builtin_name(name, &known),
                None => Ok(()),
            };
            checked
                .map_err(|problem| warn(format_args!("{shown}: {problem}")))
                .is_ok()
        })
        .collect()
}

/// Whether `--allow` takes this name. That of a native module comes from its folder, so it can be anything.
fn can_be_named(module: &str, origin: Option<&str>) -> bool {
    origin.is_none() || check_native_name(module).is_ok()
}

/// `origin` is only known for a native module.
fn refusal_for(module: &str, origin: Option<&str>) -> String {
    let from = origin.map_or_else(String::new, |origin| format!(" from {origin}"));
    let how_to_allow = if !can_be_named(module, origin) {
        "--allow only takes names with English letters, digits, `-`, `_` and `.`, so rename its folder, or allow everything with -A"
            .to_owned()
    } else {
        format!(
            "To allow it, run neoc with {}, or allow everything with -A",
            flag_to_allow(module)
        )
    };
    format!("permission denied for module `{module}`{from}. {how_to_allow}")
}

/// All the names with an `@` that people can allow, in order.
fn builtin_names() -> Vec<String> {
    let modules = packages::MODULES.iter();
    let mut names: Vec<_> = modules.flat_map(Module::names_to_allow).collect();
    names.sort();
    names.dedup();
    names
}

fn is_covered(module: &str, names: &BTreeSet<String>) -> bool {
    names_that_cover(module).any(|name| names.contains(name))
}

/// The module itself, and those that it is inside of: `@rust/std` brings `@rust/std/fs`, but not the other way around.
fn names_that_cover(module: &str) -> impl Iterator<Item = &str> {
    let around = module.match_indices('/').map(|(end, _)| &module[..end]);
    around.chain([module])
}

/// Native modules are not looked for, but have names like those of repositories. Any other name is a mistake.
fn check_native_name(name: &str) -> Result<(), String> {
    let is_allowed = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
    if name.is_empty() || !name.chars().all(is_allowed) {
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

impl Grants {
    /// The names that one question is about: all that the project lists and that are still open, if the module is one of
    /// them. A native module is asked for by itself, because the question shows where it is from.
    fn names_to_ask<'a>(&'a self, module: &'a str, origin: Option<&str>) -> Vec<&'a str> {
        let listed = &self.of_all_vms.0.listed;
        if origin.is_some() || !is_covered(module, listed) {
            return vec![module];
        }
        let refused = self.refused.borrow();
        let is_open = |name: &&str| !self.is_allowed(name, None) && !is_covered(name, &refused);
        let names = listed.iter().map(String::as_str);
        let names = names.filter(|name| name.starts_with('@'));
        names.filter(is_open).collect()
    }

    /// Also says if the project asks for the module, which alone does not count.
    fn refusal(&self, module: &str, origin: Option<&str>) -> String {
        let shared = &self.of_all_vms.0;
        let refusal = refusal_for(module, origin);
        match &shared.list_file {
            Some(file) if is_covered(module, &shared.listed) => {
                let file = visible(&file.to_string_lossy());
                format!(
                    "{refusal}. {file} asks for it, but that only counts once you have accepted it at a terminal"
                )
            }
            _ => refusal,
        }
    }
}

impl Permissions for Grants {
    fn is_allowed(&self, module: &str, origin: Option<&str>) -> bool {
        self.of_all_vms.0.everything
            || REACH_NOTHING.contains(&module)
            || is_covered(module, &self.of_all_vms.allowed().names)
            || self.of_all_vms.is_answered(module, origin)
    }

    fn ask(&self, module: &str, origin: Option<&str>, place: &str) -> Result<(), String> {
        if is_covered(module, &self.refused.borrow()) {
            return Err(self.refusal(module, origin));
        }
        if let Some(sources) = &self.sources_to_show
            && can_be_named(module, origin)
            // What another thread prints could change what a question seems to say.
            && !self.of_all_vms.0.has_created_vm.load(Ordering::Relaxed)
        {
            let line = sources.line_at(place);
            let names = self.names_to_ask(module, origin);
            let question = Question {
                name: module,
                origin,
                place,
                line: line.as_deref(),
                names: &names,
                list_file: self.of_all_vms.0.list_file.as_deref(),
                always_for: self
                    .of_all_vms
                    .scope_to_keep_in(module, origin)
                    .map(Scope::always_for),
            };
            let answer = question.ask();
            if answer == Answer::No {
                let names = names.iter().map(|&name| name.to_owned());
                self.refused.borrow_mut().extend(names);
            } else {
                self.of_all_vms.allow_for_run(&names, origin);
                if answer == Answer::Always {
                    self.of_all_vms.keep(&names, origin);
                }
                return Ok(());
            }
        }
        Err(self.refusal(module, origin))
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
        for module in ["@rust", "@rust/stdio", "pears"] {
            assert!(!is_covered(module, &names), "{module}");
        }
    }

    #[test]
    fn a_native_module_is_named_like_a_repository() {
        for name in ["pears", "Pears-2_x.luau"] {
            assert!(check_native_name(name).is_ok(), "{name}");
        }
        for name in ["", "a b", "a/b", "p\u{e9}ars", "a\n"] {
            assert!(check_native_name(name).is_err(), "{name}");
        }
    }
}
