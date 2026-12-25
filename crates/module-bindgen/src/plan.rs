//! What the bindgen decided: an answer for every public item of a crate.
//!
//! Everything that is printed comes from here, so that it cannot disagree.

use std::{
    collections::{BTreeMap, BTreeSet, btree_map::Entry},
    iter,
};

pub use crate::systems::{System, Systems};

/// The answers for one crate.
pub struct Plan {
    pub crate_name: String,
    pub systems: Systems,
    /// Sorted by path.
    pub items: Vec<Item>,
}

/// A public item of the crate.
pub struct Item {
    /// The best path to the item, with `r#` before a keyword as in Rust source. If the crate has no name for
    /// it, this only describes it. To compile, there is [`Binding::source`].
    pub path: String,
    /// What rustc calls it, such as `function` or `struct`.
    pub kind: &'static str,
    /// As the crate has it, in Markdown.
    pub documentation: String,
    /// Where this is the answer: some or all of those of the plan.
    pub systems: Systems,
    pub answer: Answer,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Answer {
    /// Scripts get it.
    Offered(Offer),
    /// Why they do not.
    NotAvailable(String),
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Offer {
    /// A module or a type: a table with the names of what is inside.
    Table,
    /// If the caller chooses a type, there is a binding for each that fits. Never empty.
    Function(Vec<Binding>),
}

/// How a script calls a function. Only `source` is there to be compiled.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Binding {
    pub parameters: Vec<Parameter>,
    pub result: Type,
    pub error: Option<CodeSource>,
    /// The Rust expression that `Vm::offer` takes, as rustc has built it: the function itself, or a
    /// closure around the call. It works wherever the crate, `luau_vm` and `std` have these names.
    ///
    /// Nobody corrects what is generated, and it can have warnings, such as about a function that Rust no
    /// longer recommends. So a file of bindings begins with `#![allow(warnings, clippy::all)]`. It has no
    /// `use`, which could bring a trait with a `kind()` of its own, and so another code for an error.
    pub source: String,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Parameter {
    /// `None` where rustc has none: for a pattern, as in `(x, y): (f64, f64)`, for `_`, and for what makes a
    /// variant or a struct, as in `Some(..)`.
    pub name: Option<String>,
    pub of: Type,
}

/// A type that `luau-vm` takes or gives.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Type {
    /// For people, with names as short as rustc can make them.
    pub rust: String,
    pub luau: LuauType,
}

/// What a value of Rust is in a script.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum LuauType {
    Nothing,
    Number,
    Boolean,
    /// Bytes too: Luau's texts need not be UTF-8.
    Text,
    Texts,
    U64,
    I64,
    /// A value of this type, which the script holds.
    Held(HeldType),
}

/// The type of a value that scripts hold.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HeldType {
    /// Where Rust source finds it, such as `std::time::Duration`.
    pub path: String,
    /// The crate that defines it, such as `core`. With the path there, it is the same whichever crate offers the type.
    pub defining_crate: String,
    /// Where it is defined in that crate, such as `::time::Duration`.
    pub definition_path: String,
}

/// Where the code of a function's error comes from. Every code is a name as in `not_found`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum CodeSource {
    /// From what the error's method `kind()` returns, if that has a name. Otherwise from the name of the
    /// error's type.
    Kind { otherwise: String },
    /// Always from the name of the error's type.
    Fixed(String),
}

/// `kReserved` in Luau's `Lexer.cpp`. A test compares the two.
pub(crate) const LUAU_KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

impl Plan {
    /// One plan from those of the same crate for several systems. Where they do not agree, there is an item for
    /// each answer. The documentation is that of the first plan with the item.
    ///
    /// Fails without a plan, for those of different crates, and for two that are about one [`System`], since the bindings could not tell them
    /// apart: such as for Linux with another C library.
    pub fn merge(plans: impl IntoIterator<Item = Self>) -> Result<Self, String> {
        let mut plans = plans.into_iter();
        let first = plans.next().ok_or("there is no plan to merge")?;
        let mut merged = Self {
            crate_name: first.crate_name.clone(),
            systems: Systems::new(),
            items: Vec::new(),
        };
        let mut items = BTreeMap::new();
        // Each system can define a type somewhere else, as `std` does in `sys`. To scripts, it is one type.
        let mut held_types = BTreeMap::new();
        for plan in iter::once(first).chain(plans) {
            if plan.crate_name != merged.crate_name {
                let (one, other) = (merged.crate_name, plan.crate_name);
                return Err(format!(
                    "the plans are for two crates, `{one}` and `{other}`"
                ));
            }
            if let Some(System { os, arch }) = merged.systems.intersection(&plan.systems).next() {
                return Err(format!("two plans are for {os} with {arch}"));
            }
            merged.systems.extend(plan.systems);
            let mut occurrences = BTreeMap::new();
            for mut item in plan.items {
                for of in held_types_in(&mut item.answer) {
                    let first = held_types.entry(of.path.clone());
                    of.clone_from(first.or_insert_with(|| of.clone()));
                }
                let names: Vec<_> = item.names().map(str::to_owned).collect();
                let key = (names, item.kind, item.answer.clone());
                // A crate can have several items with the same path and answer.
                let occurrence = occurrences.entry(key.clone()).or_insert(0);
                *occurrence += 1;
                match items.entry((key, *occurrence)) {
                    Entry::Vacant(place) => {
                        place.insert(item);
                    }
                    Entry::Occupied(mut before) => before.get_mut().systems.extend(item.systems),
                }
            }
        }
        merged.items = items.into_values().collect();
        Ok(merged)
    }
}

impl Plan {
    /// The types of the values that scripts hold.
    pub(crate) fn held_types(&self) -> BTreeSet<&HeldType> {
        let bindings = self.items.iter().filter_map(|item| match &item.answer {
            Answer::Offered(Offer::Function(bindings)) => Some(bindings),
            _ => None,
        });
        let types = bindings.flatten().flat_map(Binding::types);
        let held = types.filter_map(|of| match &of.luau {
            LuauType::Held(of) => Some(of),
            _ => None,
        });
        held.collect()
    }
}

fn held_types_in(answer: &mut Answer) -> impl Iterator<Item = &mut HeldType> {
    let bindings = match answer {
        Answer::Offered(Offer::Function(bindings)) => &mut bindings[..],
        _ => &mut [],
    };
    let types = bindings.iter_mut().flat_map(Binding::types_mut);
    types.filter_map(|of| match &mut of.luau {
        LuauType::Held(of) => Some(of),
        _ => None,
    })
}

impl Binding {
    /// Those of the parameters, and then that of the result.
    pub(crate) fn types(&self) -> impl Iterator<Item = &Type> {
        let of_parameters = self.parameters.iter().map(|parameter| &parameter.of);
        of_parameters.chain([&self.result])
    }

    fn types_mut(&mut self) -> impl Iterator<Item = &mut Type> {
        let of_parameters = self
            .parameters
            .iter_mut()
            .map(|parameter| &mut parameter.of);
        of_parameters.chain([&mut self.result])
    }
}

/// The names in a path, as scripts have them: without the `r#` of keywords.
pub(crate) fn names_in(path: &str) -> impl Iterator<Item = &str> {
    path.split("::")
        .map(|name| name.strip_prefix("r#").unwrap_or(name))
}

impl Item {
    /// With the names that scripts have, so without the `r#` of keywords, but with the `::` of Rust.
    pub fn path_in_report(&self) -> String {
        self.names().collect::<Vec<_>>().join("::")
    }

    /// Its name in the table that it is in.
    pub fn name(&self) -> &str {
        self.names().last().unwrap_or_default()
    }

    /// Whether Luau takes the name after a dot. Others need `table["end"]`.
    pub fn is_luau_name(&self) -> bool {
        is_luau_name(self.name())
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        names_in(&self.path)
    }
}

pub(crate) fn is_luau_name(name: &str) -> bool {
    let is_allowed = |character: char| character.is_ascii_alphanumeric() || character == '_';
    name.chars().all(is_allowed)
        && !name.starts_with(|first: char| first.is_ascii_digit())
        && !LUAU_KEYWORDS.contains(&name)
}
