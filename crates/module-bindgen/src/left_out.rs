//! What a package leaves out of its native module although the module could have it, such as `std::process::exit` in a
//! program that runs other people's scripts. Its manifest names each function and loop by the path that the report has,
//! and says why.
//!
//! A module is for several systems, and each chooses the path of an item on its own. No function of one system is
//! looked for on another: in doubt, the author has to say which path is meant where.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::{
    plan::{Answer, Binding, Item, Loop, Needs, NotNative, Offer, Plan},
    systems::{System, Systems, restriction},
};

const FUNCTIONS: &str = "functions-left-out";
const LOOPS: &str = "loops-left-out";

/// The entries of each table, by their paths. By default, nothing is left out.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct LeftOut {
    functions: BTreeMap<String, Entry>,
    loops: BTreeMap<String, Entry>,
}

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    reason: String,
    /// The names of the systems that have it, as the report has them. `None` for all.
    only_on: Option<Vec<String>>,
}

impl Entry {
    fn names(&self, system: &System) -> bool {
        let System { os, arch } = system;
        let both = format!("{os} with {arch}");
        let only_on = self.only_on.as_ref();
        only_on.is_none_or(|named| {
            let mut named = named.iter();
            named.any(|name| name == os || name == arch || *name == both)
        })
    }
}

impl LeftOut {
    /// From `package.metadata.module-bindgen` as `cargo metadata` gives it, which is `null` without one. What it does not
    /// know is an error, or a mistake in a name would leave nothing out.
    pub fn from_metadata(metadata: &Value) -> Result<Self, String> {
        let mut left_out = Self::default();
        if metadata.is_null() {
            return Ok(left_out);
        }
        let name = "package.metadata.module-bindgen";
        let tables = metadata.as_object();
        let tables = tables.ok_or_else(|| format!("`{name}` is not a table"))?;
        for (key, table) in tables {
            let entries = match key.as_str() {
                FUNCTIONS => &mut left_out.functions,
                LOOPS => &mut left_out.loops,
                _ => return Err(format!("`{name}` cannot have `{key}`")),
            };
            *entries = entries_of(&format!("{name}.{key}"), table)?;
        }
        Ok(left_out)
    }

    /// Takes what is selected from the plans for a native module, each for one system. Fails with everything that leaves
    /// a doubt: an entry whose path leads to nothing on a system that it is for, or to something on another.
    pub(crate) fn take_from(&self, plans: &mut [Plan]) -> Result<(), String> {
        let all: Systems = plans.iter().flat_map(|plan| plan.systems.clone()).collect();
        let mut chosen = vec![Chosen::new(); plans.len()];
        let mut errors = Vec::new();
        let functions = self.functions.iter().map(|one| (Kind::Function, one));
        let loops = self.loops.iter().map(|one| (Kind::Loop, one));
        for (kind, (path, entry)) in functions.chain(loops) {
            let mut is_somewhere = false;
            let (mut lacking, mut unnamed) = (Systems::new(), Systems::new());
            for (plan, chosen) in plans.iter().zip(&mut chosen) {
                let meant = kind.at(&plan.items, path);
                is_somewhere |= !meant.is_empty();
                if !plan.systems.iter().any(|system| entry.names(system)) {
                    if !meant.is_empty() {
                        unnamed.extend(plan.systems.clone());
                    }
                } else if meant.is_empty() {
                    lacking.extend(plan.systems.clone());
                } else {
                    for one in meant {
                        let reasons = chosen.entry((kind, one.to_owned())).or_default();
                        if !reasons.contains(&&*entry.reason) {
                            reasons.push(&entry.reason);
                        }
                    }
                }
            }
            if is_somewhere {
                errors.extend(kind.doubts(path, &lacking, &unnamed, &all));
            } else if !lacking.is_empty() {
                errors.push(kind.nowhere(path));
            }
            // Otherwise it is for other systems than those of this module, which do not have it either.
        }
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        for (plan, chosen) in plans.iter_mut().zip(&chosen) {
            for item in &mut plan.items {
                if let Some(reason) = Kind::Function.reason_in(chosen, item) {
                    leave_out_function(item, &reason);
                }
                if let Some(reason) = Kind::Loop.reason_in(chosen, item) {
                    leave_out_loop(item, &reason);
                }
            }
        }
        Ok(())
    }
}

/// The reasons for what the entries mean on one system, in the order of their paths.
type Chosen<'a> = BTreeMap<(Kind, String), Vec<&'a str>>;

/// What the table of an entry says that it names.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Function,
    Loop,
}

impl Kind {
    /// What tells apart what an entry can mean on one system: the definition of a function, which a type alias can list
    /// a second time, or the table that has the loop.
    fn of(self, item: &Item) -> Option<&str> {
        match self {
            Self::Function => item.origin.function.as_deref(),
            Self::Loop => {
                let has_loop = matches!(item.answer, Answer::Offered(Offer::Table(Some(_))));
                has_loop.then_some(&item.path)
            }
        }
    }

    fn at<'a>(self, items: &'a [Item], path: &str) -> BTreeSet<&'a str> {
        let at_path = items
            .iter()
            .filter(|item| item.origin.paths.iter().any(|one| one == path));
        at_path.filter_map(|item| self.of(item)).collect()
    }

    fn reason_in(self, chosen: &Chosen, item: &Item) -> Option<String> {
        let reasons = chosen.get(&(self, self.of(item)?.to_owned()))?;
        Some(reasons.join("; "))
    }

    /// For a path that leads to nothing on any system.
    fn nowhere(self, path: &str) -> String {
        let problem = match self {
            Self::Function => format!("there is no function `{path}` to leave out"),
            Self::Loop => {
                format!("scripts cannot loop over `{path}`, so there is no loop to leave out")
            }
        };
        format!("{problem}: `module-bindgen CRATE` prints the paths")
    }

    /// For a path that leads somewhere, but not where its entry says.
    fn doubts(
        self,
        path: &str,
        lacking: &Systems,
        unnamed: &Systems,
        all: &Systems,
    ) -> impl Iterator<Item = String> {
        // `None` of `restriction` is for all systems.
        let on = |some| restriction(some, all);
        let lacking = (!lacking.is_empty()).then(|| {
            let on = on(lacking).unwrap_or_else(|| "on every system".to_owned());
            let problem = match self {
                Self::Function => format!("there is no function `{path}` to leave out {on}"),
                Self::Loop => format!("scripts cannot loop over `{path}` {on}"),
            };
            format!("{problem}: say with `only-on` which systems have it, and add an entry for its path there if it has another")
        });
        let unnamed = (!unnamed.is_empty()).then(|| {
            let on = on(unnamed).map_or("on every system".to_owned(), |on| format!("{on} too"));
            let what = match self {
                Self::Function => "",
                Self::Loop => "the loop over ",
            };
            format!("{what}`{path}` is {on}, which its `only-on` does not name")
        });
        lacking.into_iter().chain(unnamed)
    }
}

/// What the generator has against a signature of its own stays in the reason.
fn leave_out_function(item: &mut Item, reason: &str) {
    match &mut item.answer {
        Answer::NotAvailable(own) => *own = with_own_reason(reason, Some(own)),
        Answer::Offered(Offer::Function(bindings)) => {
            bindings
                .iter_mut()
                .for_each(|binding| leave_out(binding, reason));
        }
        Answer::Offered(Offer::Table(_)) => {}
    }
}

fn leave_out_loop(item: &mut Item, reason: &str) {
    match &mut item.answer {
        Answer::Offered(Offer::Table(Some(Loop::Offered(entries)))) => leave_out(entries, reason),
        Answer::Offered(Offer::Table(Some(Loop::NotAvailable(own)))) => {
            *own = with_own_reason(reason, Some(own));
        }
        _ => {}
    }
}

fn leave_out(binding: &mut Binding, reason: &str) {
    let own = binding.native.take().and_then(Result::err);
    let reason = with_own_reason(reason, own.as_ref().map(|own| &*own.reason));
    binding.native = Some(Err(NotNative::needing(Needs::LeftOut, reason)));
}

/// The package's reason, and then that of the generator, if it could not offer it anyway.
fn with_own_reason(reason: &str, own: Option<&str>) -> String {
    let reason = format!("the package leaves it out: {reason}");
    match own {
        Some(own) => format!("{reason}. It could not be offered anyway: {own}"),
        None => reason,
    }
}

fn entries_of(name: &str, table: &Value) -> Result<BTreeMap<String, Entry>, String> {
    let table = table.as_object();
    let table = table.ok_or_else(|| format!("`{name}` is not a table"))?;
    let entries = table.iter().map(|(path, value)| {
        let entry = entry(&format!("{name}.\"{path}\""), value)?;
        Ok((path.clone(), entry))
    });
    entries.collect()
}

/// A reason, or a table that also says which systems have what it names.
fn entry(name: &str, value: &Value) -> Result<Entry, String> {
    let (reason, only_on) = match value.as_object() {
        Some(table) => {
            let mut keys = table.keys();
            if let Some(key) = keys.find(|key| !["reason", "only-on"].contains(&key.as_str())) {
                return Err(format!("`{name}` cannot have `{key}`"));
            }
            (table.get("reason"), table.get("only-on"))
        }
        None => (Some(value), None),
    };
    // The report has each reason in a line of its list.
    let is_one_line = |reason: &&str| !reason.trim().is_empty() && !reason.contains(['\n', '\r']);
    let reason = reason.and_then(Value::as_str).filter(is_one_line);
    let reason =
        reason.ok_or_else(|| format!("`{name}` needs a reason, which is a text of one line"))?;
    let only_on = only_on.map(|list| {
        let list = list.as_array().filter(|list| !list.is_empty());
        let texts = list.and_then(|list| {
            let texts = list.iter().map(|one| one.as_str().map(str::to_owned));
            texts.collect::<Option<Vec<_>>>()
        });
        texts.ok_or_else(|| {
            format!("`{name}` needs `only-on` to be a list of systems, such as [\"windows\"]")
        })
    });
    Ok(Entry {
        reason: reason.to_owned(),
        only_on: only_on.transpose()?,
    })
}
