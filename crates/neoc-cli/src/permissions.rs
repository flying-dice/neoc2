//! Which modules the scripts may load. Whoever runs `neoc` says it: with `--allow`, in `NEOC_ALLOW`, or as an answer at
//! the terminal.

use std::{
    borrow::Cow,
    cell::LazyCell,
    collections::BTreeSet,
    env,
    future::poll_fn,
    pin::pin,
    sync::{Arc, Mutex, MutexGuard},
    task::Poll,
};

use luau_vm::{Module, Permissions, RunEnd};
use tokio::sync::{MutexGuard as AsyncMutexGuard, Notify};

use crate::{
    arguments::{Arguments, names_in},
    files::modules_of_lute,
    locks::lock,
    question::{Answer, Question},
    sources::Sources,
    terminal,
};

/// The same names as for `--allow`. A program that a script starts gets it too, unlike the flag.
const VARIABLE: &str = "NEOC_ALLOW";

/// The modules that reach nothing outside of the script, and so need no permission. To add one, look at what each of its
/// functions calls, and at the methods of the values that it returns: a script can call those without this module. A test
/// shows the functions that a new Rust adds.
const REACH_NOTHING: [&str; 10] = [
    "@lute/task",
    // A worker is another VM of the program, with the same permissions.
    "@lute/vm",
    "@rust/std/any",
    "@rust/std/cmp",
    "@rust/std/convert",
    "@rust/std/hint",
    "@rust/std/mem",
    "@rust/std/primitive",
    "@rust/std/str",
    "@rust/std/string",
];

/// One for a script and all of its workers.
#[derive(Clone)]
pub struct Grants(Arc<Shared>);

struct Shared {
    everything: bool,
    /// Set if somebody can answer at a terminal.
    sources_to_show: Option<Sources>,
    names: Mutex<Names>,
    /// Whoever asks at the terminal holds this, so that there is one question at a time.
    turn: tokio::sync::Mutex<()>,
    /// Told of each new answer, for those that wait for their turn.
    has_new_answer: Notify,
}

struct Names {
    allowed: BTreeSet<String>,
    /// Those that got a no at the terminal, so that a script cannot repeat the question until it gets a yes.
    refused: BTreeSet<String>,
}

/// What comes first for whoever waits to ask about a module.
enum Next<'a> {
    /// Nobody else asks until this is gone.
    Ask(AsyncMutexGuard<'a, ()>),
    /// Somebody else has got the answer.
    Answered(Result<(), String>),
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
        Ok(Self(Arc::new(Shared {
            everything: arguments.allows_everything,
            sources_to_show: can_ask.then(Sources::new),
            names: Mutex::new(Names {
                allowed: arguments.allowed.iter().cloned().chain(variable).collect(),
                refused: BTreeSet::new(),
            }),
            turn: tokio::sync::Mutex::default(),
            has_new_answer: Notify::new(),
        })))
    }

    fn names(&self) -> MutexGuard<'_, Names> {
        lock(&self.0.names)
    }

    /// If the module needs no question any more.
    fn earlier_answer(&self, module: &str) -> Option<Result<(), String>> {
        let names = self.names();
        if is_covered(module, &names.allowed) {
            return Some(Ok(()));
        }
        let is_refused = names.refused.contains(module);
        is_refused.then(|| Err(refusal_for(module)))
    }

    /// Waits for the turn to ask, or for an answer about this module to a question of another one.
    async fn turn_or_answer(&self, module: &str) -> Next<'_> {
        let mut turn = pin!(self.0.turn.lock());
        loop {
            // It also hears of an answer that comes between the look and the wait.
            let mut has_new_answer = pin!(self.0.has_new_answer.notified());
            if let Some(answer) = self.earlier_answer(module) {
                return Next::Answered(answer);
            }
            let turn = poll_fn(|context| match turn.as_mut().poll(context) {
                Poll::Ready(turn) => Poll::Ready(Some(turn)),
                Poll::Pending => has_new_answer.as_mut().poll(context).map(|()| None),
            });
            if let Some(turn) = turn.await {
                // Whoever had it may have got the answer just now.
                let answer = self.earlier_answer(module);
                return answer.map_or(Next::Ask(turn), Next::Answered);
            }
        }
    }

    fn note_answer(&self, module: &str, answer: impl FnOnce(&mut Names) -> &mut BTreeSet<String>) {
        answer(&mut self.names()).insert(module.to_owned());
        self.0.has_new_answer.notify_waiters();
    }

    /// Where to add what is loaded, if a question can show it.
    pub fn sources_to_show(&self) -> Option<Sources> {
        self.0.sources_to_show.clone()
    }
}

fn refusal_for(module: &str) -> String {
    format!(
        "permission denied for module `{module}`. To allow it, run neoc with --allow {module}, or allow everything \
         with -A"
    )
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
        "@neoc/program" => Some("@lute/process".to_owned()),
        "@neoc/task" => Some("@lute/task".to_owned()),
        "@neoc/vm" => Some("@lute/vm".to_owned()),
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
        self.0.everything
            || REACH_NOTHING.contains(&module)
            || is_covered(module, &self.names().allowed)
    }

    fn ask(&self, module: &str, place: &str, end: &RunEnd) -> Result<(), String> {
        let module = &*name_to_allow(module);
        let _turn = match end.wait(self.turn_or_answer(module)) {
            Some(Next::Ask(turn)) => turn,
            Some(Next::Answered(answer)) => return answer,
            None => return Err(refusal_for(module)),
        };
        if let Some(sources) = &self.0.sources_to_show {
            let line = sources.line_at(place);
            let question = Question {
                name: module,
                place,
                line: line.as_deref(),
            };
            match question.ask(end) {
                Answer::Allow => {
                    self.note_answer(module, |names| &mut names.allowed);
                    return Ok(());
                }
                Answer::Deny => {
                    self.note_answer(module, |names| &mut names.refused);
                }
                Answer::Cancelled => {}
            }
        }
        Err(refusal_for(module))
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
