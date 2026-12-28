//! Which modules the scripts may load. Whoever runs `neoc` says it: with `--allow`, in `NEOC_ALLOW`, or as an answer at
//! the terminal.

use std::{
    borrow::Cow,
    cell::{LazyCell, RefCell},
    collections::BTreeSet,
    env,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use luau_vm::{Module, Permissions};

use crate::{
    arguments::{Arguments, flag_to_allow, names_in},
    files::modules_of_lute,
    native::NativeOrigins,
    question::Question,
    sources::Sources,
    terminal,
};

/// The same names as for `--allow`. A program that a script starts gets it too, unlike the flag.
const VARIABLE: &str = "NEOC_ALLOW";

/// The modules that reach nothing outside of the script but a clock and random bytes, and so need no permission. To add one, look at what each of its
/// functions calls, and at the methods of the values that it returns: a script can call those without this module. A test
/// shows the functions that a new Rust adds.
const REACH_NOTHING: [&str; 13] = [
    "@lute/crypto",
    "@lute/task",
    "@lute/time",
    // What runs in the other VM needs the same permissions as the script.
    "@lute/vm",
    "@neoc/handles",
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
    /// Those that got a no at the terminal, so that a script cannot repeat the question until it gets a yes.
    refused: RefCell<BTreeSet<String>>,
}

/// What is the same in the VM of the script and in those from `vm.create`.
#[derive(Clone)]
pub struct SharedGrants(Arc<Shared>);

struct Shared {
    everything: bool,
    allowed: Mutex<BTreeSet<String>>,
    native_origins: NativeOrigins,
    /// Whether a script has used `vm.create`, also if all other VMs have ended.
    has_created_vm: AtomicBool,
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

    fn allowed(&self) -> MutexGuard<'_, BTreeSet<String>> {
        let allowed = self.0.allowed.lock();
        allowed.unwrap_or_else(PoisonError::into_inner)
    }
}

impl Grants {
    /// Fails for a name with an `@` that no module has, and for one that no native module can have.
    pub fn new(arguments: &Arguments, modules: &[Module]) -> Result<Self, String> {
        let variable = env::var_os(VARIABLE).unwrap_or_default();
        let variable: Vec<_> = names_in(&variable.to_string_lossy()).collect();
        let known = LazyCell::new(|| builtin_names(modules));
        // The names of the modules are only made for a name with an `@`.
        let check = |name: &String| match name.strip_prefix('@') {
            Some(_) => check_builtin_name(name, &known),
            None => check_native_name(name),
        };
        for (place, names) in [("--allow", &arguments.allowed), (VARIABLE, &variable)] {
            let result = names.iter().try_for_each(check);
            result.map_err(|problem| format!("{place}: {problem}"))?;
        }
        let can_ask = arguments.can_ask && !arguments.allows_everything && terminal::can_prompt();
        let allowed = arguments.allowed.iter().cloned().chain(variable).collect();
        Ok(Self {
            of_all_vms: SharedGrants(Arc::new(Shared {
                everything: arguments.allows_everything,
                allowed: Mutex::new(allowed),
                native_origins: NativeOrigins::default(),
                has_created_vm: AtomicBool::new(false),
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
fn builtin_names(modules: &[Module]) -> Vec<String> {
    let mut names = modules_of_lute();
    let of_rust = modules.iter().flat_map(Module::names_to_allow);
    names.extend(of_rust.filter(|name| lute_module_for(name).is_none()));
    names.sort();
    names.dedup();
    names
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

/// The module of Lute's library that is made of this one of Rust. Its permission is for both, so that this one is no way
/// around it. `None` for a module that has a permission of its own.
fn lute_module_for(module: &str) -> Option<String> {
    match module {
        "@neoc/program" | "@rust/lute/environment" => Some("@lute/process".to_owned()),
        "@neoc/fs" => Some("@lute/fs".to_owned()),
        "@neoc/stdio" => Some("@lute/io".to_owned()),
        "@neoc/luau" => Some("@lute/luau".to_owned()),
        "@neoc/crypto" => Some("@lute/crypto".to_owned()),
        "@neoc/task" => Some("@lute/task".to_owned()),
        "@neoc/time" => Some("@lute/time".to_owned()),
        "@neoc/vm" => Some("@lute/vm".to_owned()),
        "@rust/lute/net_client" => Some("@lute/net/client".to_owned()),
        "@rust/lute/net_server" => Some("@lute/net/server".to_owned()),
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
        self.of_all_vms.0.everything
            || REACH_NOTHING.contains(&module)
            || is_covered(module, &self.of_all_vms.allowed())
    }

    fn ask(&self, module: &str, origin: Option<&str>, place: &str) -> Result<(), String> {
        let module = &*name_to_allow(module);
        if self.refused.borrow().contains(module) {
            return Err(refusal_for(module, origin));
        }
        if let Some(sources) = &self.sources_to_show
            && can_be_named(module, origin)
            // What another thread prints could change what a question seems to say.
            && !self.of_all_vms.0.has_created_vm.load(Ordering::Relaxed)
        {
            let line = sources.line_at(place);
            let question = Question {
                name: module,
                origin,
                place,
                line: line.as_deref(),
            };
            if question.ask() {
                self.of_all_vms.allowed().insert(module.to_owned());
                return Ok(());
            }
            self.refused.borrow_mut().insert(module.to_owned());
        }
        Err(refusal_for(module, origin))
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
        for name in ["pears", "Pears-2_x.luau"] {
            assert!(check_native_name(name).is_ok(), "{name}");
        }
        for name in ["", "a b", "a/b", "p\u{e9}ars", "a\n"] {
            assert!(check_native_name(name).is_err(), "{name}");
        }
    }
}
