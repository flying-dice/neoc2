//! What the bindgen decided: an answer for every public item of a crate.
//!
//! Everything that is printed comes from here, so that it cannot disagree.

use std::{
    collections::{BTreeMap, BTreeSet, btree_map},
    fmt::{self, Display, Formatter},
    iter,
};

use crate::systems::restriction;
pub use crate::systems::{System, Systems};

/// The answers for one crate.
pub struct Plan {
    pub crate_name: String,
    /// As in [`Definition::crate_id`], of this crate on each system.
    pub(crate) crate_ids: BTreeSet<u64>,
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

impl Binding {
    /// Whether a script can pass the same to both, so that what it passes does not say which one it calls. It can leave out the last
    /// arguments if they are optional.
    pub(crate) fn shares_a_call_with(&self, other: &Self) -> bool {
        let (one, other) = (&self.parameters, &other.parameters);
        let shared = one.len().min(other.len());
        let mut both = one.iter().zip(other);
        let mut rest = one[shared..].iter().chain(&other[shared..]);
        both.all(|(one, other)| one.of.luau.shares_a_value_with(&other.of.luau))
            && rest.all(|parameter| matches!(parameter.of.luau, LuauType::Optional(_)))
    }

    /// Whether it takes all that the other one takes, and gives the same.
    pub(crate) fn replaces(&self, other: &Self) -> bool {
        let mut both = self.parameters.iter().zip(&other.parameters);
        self.parameters.len() == other.parameters.len()
            && self.result.luau == other.result.luau
            && both.all(|(one, other)| one.of.luau == LuauType::Any || one.of.luau == other.of.luau)
    }

    /// Gives the type parameters the names of those of the other one, if they are in the same places.
    fn take_names_from(&mut self, other: &Self) -> bool {
        fn names(of: &Binding) -> Vec<Vec<&str>> {
            of.types().map(|one| one.luau.chosen()).collect()
        }
        let in_parameters = 0..self.parameters.len();
        let (own, others) = (names(self), names(other));
        let is_same_length = |(one, other): (&Vec<_>, &Vec<_>)| one.len() == other.len();
        if self.parameters.len() != other.parameters.len()
            || !iter::zip(&own[in_parameters.clone()], &others[in_parameters.clone()])
                .all(is_same_length)
        {
            return false;
        }
        let (mut there, mut back) = (BTreeMap::new(), BTreeMap::new());
        let pairs = iter::zip(&own[in_parameters.clone()], &others[in_parameters]);
        for (one, other) in pairs.flat_map(|(own, others)| iter::zip(own, others)) {
            if *there.entry(*one).or_insert(*other) != *other
                || *back.entry(*other).or_insert(*one) != *one
            {
                return false;
            }
        }
        let there: BTreeMap<_, _> = there
            .into_iter()
            .map(|(one, other)| (one.to_owned(), other.to_owned()))
            .collect();
        for name in self.types_mut().flat_map(|one| one.luau.chosen_mut()) {
            if let Some(other) = there.get(name) {
                name.clone_from(other);
            }
        }
        true
    }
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
    /// A value of this type, which the script holds, and what its parameters are in the signature.
    Held(HeldType, Vec<Self>),
    /// What the script chooses, by the name that the function has for this type parameter.
    Chosen(String),
    /// A choice of the script that no parameter names, or that does not matter.
    Any,
    /// Or `nil`. Never for `Nothing`, another `Optional` or `Several`, and for a parameter not for `Held` yet.
    Optional(Box<Self>),
    /// Only for results. Two or more, each of which is something, and none is `Several`.
    Several(Vec<Self>),
}

impl LuauType {
    /// Whether `luau-vm` takes some value of a script for a parameter of either type.
    pub(crate) fn shares_a_value_with(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Optional(_), Self::Optional(_)) => true,
            (Self::Optional(inside), other) | (other, Self::Optional(inside)) => {
                inside.shares_a_value_with(other)
            }
            // A number does for an integer.
            (Self::Number | Self::U64 | Self::I64, Self::Number | Self::U64 | Self::I64) => true,
            (Self::Any, _) | (_, Self::Any) => true,
            (Self::Held(one, _), Self::Held(other, _)) => one == other,
            // The script chooses a boolean, a number, a text or a 64-bit integer, and never an object or a table.
            (Self::Chosen(_), other) | (other, Self::Chosen(_)) => {
                !matches!(other, Self::Held(..) | Self::Texts | Self::Nothing)
            }
            (one, other) => one == other,
        }
    }

    /// The types of the values in it that scripts hold.
    pub(crate) fn held(&self) -> Vec<&HeldType> {
        match self {
            Self::Held(of, _) => vec![of],
            Self::Optional(inside) => inside.held(),
            Self::Several(all) => all.iter().flat_map(Self::held).collect(),
            _ => Vec::new(),
        }
    }

    fn held_mut(&mut self) -> Vec<&mut HeldType> {
        match self {
            Self::Held(of, _) => vec![of],
            Self::Optional(inside) => inside.held_mut(),
            Self::Several(all) => all.iter_mut().flat_map(Self::held_mut).collect(),
            _ => Vec::new(),
        }
    }

    /// The names of the type parameters in it, in the order in which it has them.
    pub(crate) fn chosen_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::Chosen(name) => vec![name],
            Self::Optional(inside) => inside.chosen_mut(),
            Self::Held(_, all) | Self::Several(all) => {
                all.iter_mut().flat_map(Self::chosen_mut).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Makes `any` of the types in it, and of itself, for which `is_unknown` holds.
    pub(crate) fn forget(&mut self, is_unknown: &impl Fn(&Self) -> bool) {
        if is_unknown(self) {
            *self = Self::Any;
        }
        match self {
            Self::Optional(inside) => inside.forget(is_unknown),
            Self::Held(_, all) | Self::Several(all) => {
                all.iter_mut().for_each(|one| one.forget(is_unknown));
            }
            _ => {}
        }
    }

    pub(crate) fn chosen(&self) -> Vec<&str> {
        match self {
            Self::Chosen(name) => vec![name],
            Self::Optional(inside) => inside.chosen(),
            Self::Held(_, all) | Self::Several(all) => all.iter().flat_map(Self::chosen).collect(),
            _ => Vec::new(),
        }
    }
}

/// The type of a value that scripts hold.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HeldType {
    /// Where Rust source finds it, such as `std::time::Duration`. For a type without a public name in the crate or
    /// elsewhere, where it is defined, so Rust source cannot always have it.
    pub path: String,
    /// Where a function has it, but the crate has no public path to it. If the crate has something at the path there, that is something
    /// else, such as the type of a newer version of itself.
    pub hidden_on: Systems,
    /// The names of its type parameters, for each of which the bindings have `luau-vm`'s `Item`. Those with a default are not
    /// here, since that is what the bindings have for them.
    pub parameters: Vec<String>,
    /// Where the type is defined, with the systems on which a function has it from there. Each system can define it elsewhere.
    pub definitions: BTreeMap<Definition, Systems>,
}

/// Where a type is defined, which is the same whatever crate offers it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Definition {
    /// Such as `core`.
    pub crate_name: String,
    /// rustc's stable id of that crate, only if the crate of the plan uses several with this name, such as two versions of one.
    /// It tells them apart, but not which version each is. It changes with how the crate was built, so a single one has none:
    /// its types would be others for each build.
    pub crate_id: Option<u64>,
    /// In that crate, such as `::time::Duration`.
    pub path: String,
}

impl HeldType {
    /// As the bindings name it.
    pub(crate) fn in_source(&self) -> String {
        let path = &self.path;
        if self.parameters.is_empty() {
            return format!("::{path}");
        }
        let items = vec!["::luau_vm::Item"; self.parameters.len()];
        format!("::{path}<{}>", items.join(", "))
    }

    /// Those of these systems where the path leads to the type.
    pub(crate) fn public_on(&self, systems: &Systems) -> Systems {
        systems.difference(&self.hidden_on).cloned().collect()
    }

    /// A text made of the definitions, by which Luau's checker tells types apart. The aim is that a type has the same one in the plans
    /// of all crates, and that no two types have the same. There are exceptions, which a script that runs does not have:
    ///
    /// - What has one definition but another public path on each system is two types in a plan, both with the same identity.
    /// - A plan does not know the definition for a system where no function of its crate has the type. So a type with several
    ///   definitions is another one in the file of a crate that has it on fewer systems.
    /// - A plan only knows the versions of a crate that its own crate uses. If one crate uses two versions, their types are
    ///   other ones than in the file of a crate that uses one. If two crates use a different version each, the types of both
    ///   versions have the same identity.
    pub(crate) fn identity(&self) -> String {
        let all: Systems = self.definitions.values().flatten().cloned().collect();
        let definitions = self.definitions.iter();
        let definitions = definitions.map(|(definition, systems)| {
            let on = restriction(systems, &all).map(|on| format!(" {on}"));
            format!("{definition}{}", on.unwrap_or_default())
        });
        definitions.collect::<Vec<_>>().join(" or ")
    }
}

impl Display for Definition {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Self {
            crate_name,
            crate_id,
            path,
        } = self;
        match crate_id {
            Some(id) => write!(f, "{crate_name}#{id:x}{path}"),
            None => write!(f, "{crate_name}{path}"),
        }
    }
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
    /// Fails:
    ///
    /// - without a plan.
    /// - for one that is for several systems already. It no longer says which of its types were public on which system, so types
    ///   could stay apart that are one.
    /// - for plans of different crates.
    /// - for two plans that are about one [`System`], such as for Linux with another C library. The bindings could not tell them apart.
    pub fn merge(plans: impl IntoIterator<Item = Self>) -> Result<Self, String> {
        let mut plans: Vec<_> = plans.into_iter().collect();
        if plans.iter().any(|plan| plan.systems.len() > 1) {
            return Err("a plan for several systems cannot be merged again".to_owned());
        }
        unify_held_types(&mut plans);
        unify_type_parameters(&mut plans);
        let first = plans.first().ok_or("there is no plan to merge")?;
        let mut merged = Self {
            crate_name: first.crate_name.clone(),
            crate_ids: BTreeSet::new(),
            systems: Systems::new(),
            items: Vec::new(),
        };
        let mut items = BTreeMap::new();
        for plan in plans {
            if plan.crate_name != merged.crate_name {
                let (one, other) = (merged.crate_name, plan.crate_name);
                return Err(format!(
                    "the plans are for two crates, `{one}` and `{other}`"
                ));
            }
            if let Some(System { os, arch }) = merged.systems.intersection(&plan.systems).next() {
                return Err(format!("two plans are for {os} with {arch}"));
            }
            merged.crate_ids.extend(plan.crate_ids);
            merged.systems.extend(plan.systems);
            let mut occurrences = BTreeMap::new();
            for item in plan.items {
                let names: Vec<_> = item.names().map(str::to_owned).collect();
                let key = (names, item.kind, item.answer.clone());
                // A crate can have several items with the same path and answer.
                let occurrence = occurrences.entry(key.clone()).or_insert(0);
                *occurrence += 1;
                match items.entry((key, *occurrence)) {
                    btree_map::Entry::Vacant(place) => {
                        place.insert(item);
                    }
                    btree_map::Entry::Occupied(mut before) => {
                        before.get_mut().systems.extend(item.systems)
                    }
                }
            }
        }
        merged.items = items.into_values().collect();
        Ok(merged)
    }
}

impl Plan {
    /// The types of the values that scripts hold, with the systems where a function has them.
    pub(crate) fn held_types(&self) -> BTreeMap<&HeldType, Systems> {
        let mut held_types: BTreeMap<_, Systems> = BTreeMap::new();
        for item in &self.items {
            let Answer::Offered(Offer::Function(bindings)) = &item.answer else {
                continue;
            };
            let types = bindings.iter().flat_map(Binding::types);
            for of in types.flat_map(|of| of.luau.held()) {
                let systems = held_types.entry(of).or_default();
                systems.extend(item.systems.iter().cloned());
            }
        }
        held_types
    }

    /// In every place of every binding, so that one type can come several times.
    pub(crate) fn each_held_type_mut(&mut self) -> impl Iterator<Item = &mut HeldType> {
        let bindings = self
            .items
            .iter_mut()
            .flat_map(|item| match &mut item.answer {
                Answer::Offered(Offer::Function(bindings)) => &mut bindings[..],
                _ => &mut [],
            });
        let types = bindings.flat_map(Binding::types_mut);
        types.flat_map(|of| of.luau.held_mut())
    }
}

/// Each system can define a type somewhere else, as in a module of its own. To scripts, what has one path is one type.
/// But if one plan already has several types under a path, such as those of two versions of a crate, nothing says which of the
/// hidden ones belong together.
fn unify_held_types(plans: &mut [Plan]) {
    let of_plans: Vec<_> = plans.iter().map(Plan::held_types).collect();
    let ambiguous = paths_of_several_types(&of_plans);
    let key = |of: &HeldType| {
        // A public path leads to one type on each system.
        let is_ambiguous = !of.hidden_on.is_empty() && ambiguous.contains(&of.path);
        let definitions = is_ambiguous.then(|| of.definitions.keys().cloned().collect::<Vec<_>>());
        // One with other parameters on another system is another type for Rust and for Luau.
        (of.path.clone(), definitions, of.parameters.len())
    };
    let mut unified: BTreeMap<_, HeldType> = BTreeMap::new();
    for of in of_plans.iter().flat_map(BTreeMap::keys) {
        let add = |all: &mut HeldType| {
            all.hidden_on.extend(of.hidden_on.iter().cloned());
            for (definition, systems) in &of.definitions {
                let already = all.definitions.entry(definition.clone()).or_default();
                already.extend(systems.iter().cloned());
            }
        };
        let entry = unified.entry(key(of)).and_modify(add);
        entry.or_insert_with(|| (*of).clone());
    }
    for of in plans.iter_mut().flat_map(Plan::each_held_type_mut) {
        *of = unified[&key(of)].clone();
    }
}

/// Each system can have a function with other names for its type parameters. For Luau, those in the same places are the same.
fn unify_type_parameters(plans: &mut [Plan]) {
    let mut before: BTreeMap<Vec<String>, Vec<Binding>> = BTreeMap::new();
    for item in plans.iter_mut().flat_map(|plan| &mut plan.items) {
        let names = item.names().map(str::to_owned).collect();
        let Answer::Offered(Offer::Function(bindings)) = &mut item.answer else {
            continue;
        };
        let has_parameters = |of: &Binding| of.types().any(|one| !one.luau.chosen().is_empty());
        let before = before.entry(names).or_default();
        for binding in bindings.iter_mut().filter(|one| has_parameters(one)) {
            if !before.iter().any(|other| binding.take_names_from(other)) {
                before.push(binding.clone());
            }
        }
    }
}

/// Those that lead to several types in one plan.
fn paths_of_several_types(of_plans: &[BTreeMap<&HeldType, Systems>]) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for of_plan in of_plans {
        let mut before = BTreeSet::new();
        let repeated = of_plan.keys().filter(|of| !before.insert(&of.path));
        paths.extend(repeated.map(|of| of.path.clone()));
    }
    paths
}

impl Binding {
    /// Those of the parameters, and then that of the result.
    pub(crate) fn types(&self) -> impl Iterator<Item = &Type> {
        let of_parameters = self.parameters.iter().map(|parameter| &parameter.of);
        of_parameters.chain([&self.result])
    }

    pub(crate) fn types_mut(&mut self) -> impl Iterator<Item = &mut Type> {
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
