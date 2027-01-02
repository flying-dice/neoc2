//! What the bindgen decided: an answer for every public item of a crate.
//!
//! Everything that is printed comes from here, so that it cannot disagree.

use std::{
    collections::{BTreeMap, BTreeSet, btree_map},
    fmt::{self, Display, Formatter},
    mem, slice,
};

use crate::source::Host;
use crate::systems::restriction;
pub use crate::systems::{System, Systems};

/// The answers for one crate.
#[derive(Clone)]
pub struct Plan {
    pub crate_name: String,
    /// As in [`Definition::crate_id`], of this crate on each system.
    pub(crate) crate_ids: BTreeSet<u64>,
    pub systems: Systems,
    /// Sorted by path.
    pub items: Vec<Item>,
    /// In the plan of a native module, the systems on which a crate that it uses has a global allocator. A library has only one,
    /// so there it cannot install the one that counts.
    pub(crate) own_allocator: Systems,
}

/// A public item of the crate.
#[derive(Clone)]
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
    /// In the plan of a native module, the signatures that the bindings have and the module has not.
    pub(crate) missing: Vec<Missing>,
    pub(crate) origin: Origin,
}

/// What a package's selection of what to leave out finds an item by. It is not printed, and does not keep two items apart.
#[derive(Clone, Default)]
pub(crate) struct Origin {
    /// As in [`Item::path_in_report`], all that lead to the item on its system.
    pub paths: Vec<String>,
    /// The definition of the function that the item is, whether or not scripts get it. It is rustc's own name for it,
    /// which is only compared with those of the same system.
    pub function: Option<String>,
}

/// A signature that a native module does not have. It has no types in it, which each system can define elsewhere, so
/// that the items of two systems are one if it is the same.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Missing {
    /// As the report prints the binding.
    pub signature: String,
    pub reason: String,
    pub needs: Needs,
}

/// Why no native module can have a signature.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct NotNative {
    pub reason: String,
    /// What a native module would have to carry, if the reason says it. Otherwise the types of the signature do.
    pub needs: Option<Needs>,
}

impl NotNative {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            needs: None,
        }
    }

    pub fn needing(needs: Needs, reason: impl Into<String>) -> Self {
        Self {
            needs: Some(needs),
            ..Self::new(reason)
        }
    }
}

/// What a native module would have to carry for a signature, by why it does not have it and by its types.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Needs {
    Async,
    Objects,
    /// An `Option` of a pair inside another pair, or several results beside signatures that they cannot be combined with.
    SeveralResults,
    /// A value whose type the script chooses, or that the function only takes.
    AnyValue,
    /// Nothing: the package leaves it out.
    LeftOut,
    Other,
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
    /// A module or a type: a table with the names of what is inside. `None` for a type whose values scripts cannot hold, or that
    /// Rust cannot loop over.
    Table(Option<Loop>),
    /// If the caller chooses a type, there is a binding for each that fits. Never empty.
    Function(Vec<Binding>),
}

/// Whether scripts can loop over the values of a type, as Rust does over a reference to one.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Loop {
    /// Its `result` is what a script gets from each entry. There are no parameters, and `source` is the `ObjectType` for the type.
    Offered(Box<Binding>),
    /// Why they cannot.
    NotAvailable(String),
}

impl Offer {
    fn bindings(&self) -> &[Binding] {
        match self {
            Self::Function(bindings) => bindings,
            Self::Table(Some(Loop::Offered(entries))) => slice::from_ref(&**entries),
            Self::Table(_) => &[],
        }
    }

    fn bindings_mut(&mut self) -> &mut [Binding] {
        match self {
            Self::Function(bindings) => bindings,
            Self::Table(Some(Loop::Offered(entries))) => slice::from_mut(&mut **entries),
            Self::Table(_) => &mut [],
        }
    }
}

/// How a script calls a function. Only `source` is there to be compiled.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Binding {
    pub parameters: Vec<Parameter>,
    pub result: Type,
    pub error: Option<CodeSource>,
    /// Whether other tasks of the script run while this one waits for it.
    pub is_async: bool,
    /// The Rust expression that `Vm::offer` takes, or `Vm::offer_async`, as rustc has built it: the function itself, or a
    /// closure around the call. It works wherever the crate, `luau_vm` and `std` have these names.
    ///
    /// Nobody corrects what is generated, and it can have warnings, such as about a function that Rust no
    /// longer recommends. So a file of bindings begins with an attribute that allows them. It has no `use`, which
    /// could bring a trait with a `kind()` of its own, and so another code for an error.
    pub source: String,
    /// The source for a native module, or why none can have this. `None` if none is planned.
    pub(crate) native: Option<Result<String, NotNative>>,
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
    /// A value of this type, which the script holds, and what its type parameters are in the signature.
    Held(HeldType, Vec<Self>),
    /// What the script chooses, by the name that the function has for this type parameter: a boolean, a number, a text or a 64-bit
    /// integer.
    Chosen(String),
    /// The same if no parameter has a name for it, or if no argument says what it is.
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
            (Self::Any | Self::Chosen(_), other) | (other, Self::Any | Self::Chosen(_)) => {
                !matches!(other, Self::Held(..) | Self::Texts | Self::Nothing)
            }
            // Nothing says at run time what is in a container.
            (Self::Held(one, _), Self::Held(other, _)) => one == other,
            (one, other) => one == other,
        }
    }

    /// Whether the first or only result can be `nil`.
    pub(crate) fn can_start_with_nil(&self) -> bool {
        match self {
            Self::Nothing | Self::Optional(_) => true,
            Self::Several(all) => all.first().is_some_and(Self::can_start_with_nil),
            _ => false,
        }
    }

    /// As for `None`, which has no value at the end of an iterator. The first or only result must not be optional already.
    pub(crate) fn make_first_optional(&mut self) {
        let first = match self {
            Self::Several(all) => &mut all[0],
            only => only,
        };
        *first = Self::Optional(Box::new(first.clone()));
    }

    /// Whether it is, or has in it, a value of a type that the script chooses or that nothing says.
    pub(crate) fn has_any_value(&self) -> bool {
        match self {
            Self::Any | Self::Chosen(_) => true,
            Self::Optional(inside) => inside.has_any_value(),
            Self::Held(_, all) | Self::Several(all) => all.iter().any(Self::has_any_value),
            _ => false,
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

    /// Whether they only differ in the names of type parameters.
    pub(crate) fn has_shape_of(&self, other: &Self) -> bool {
        let without_names = |of: &Self| {
            let mut of = of.clone();
            of.chosen_mut().into_iter().for_each(String::clear);
            of
        };
        without_names(self) == without_names(other)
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
    /// Where Rust copies its values, as it does numbers.
    pub copied_on: Systems,
    /// The names of its type parameters without a default, as Luau has them. The bindings have `luau-vm`'s `Item` for each of them,
    /// and a native module that of `neoc-module`.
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
    /// As the source for this host names it. A type parameter with a default is not there, since that is what the source has for it.
    pub(crate) fn in_source(&self, host: Host) -> String {
        let path = &self.path;
        if self.parameters.is_empty() {
            return format!("::{path}");
        }
        let item = format!("{}::Item", host.crate_name());
        let items = vec![item; self.parameters.len()];
        format!("::{path}<{}>", items.join(", "))
    }

    /// The names in the definitions on these systems, which `typeof` gives, whatever path leads to the type. Each system can
    /// define it elsewhere, under another name.
    pub(crate) fn names_in_definitions(&self, on: &Systems) -> BTreeMap<&str, Systems> {
        let mut names: BTreeMap<_, Systems> = BTreeMap::new();
        for (definition, systems) in &self.definitions {
            let path = &definition.path;
            let name = path.rsplit("::").next().unwrap_or(path);
            // rustc numbers what has the same name in one place, as in `::{impl#0}::Name#1`.
            let name = name.split_once('#').map_or(name, |(name, _)| name);
            let systems: Systems = systems.intersection(on).cloned().collect();
            if !systems.is_empty() {
                names.entry(name).or_default().extend(systems);
            }
        }
        names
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
    /// each answer, and in plans of a native module also for each set of signatures that the module does not
    /// have. The documentation is that of the first plan with the item.
    ///
    /// Fails:
    ///
    /// - without a plan.
    /// - for one that is for several systems already. A type that is hidden on only some of them would
    ///   count as hidden on all, so types could stay apart that are one.
    /// - for plans of different crates.
    /// - for two plans that are about one [`System`], such as for Linux with another C library. The bindings could not tell them apart.
    /// - for a type with a different number of type parameters without a default on two systems. One path cannot stand for both.
    pub fn merge(plans: impl IntoIterator<Item = Self>) -> Result<Self, String> {
        let mut plans: Vec<_> = plans.into_iter().collect();
        if plans.iter().any(|plan| plan.systems.len() > 1) {
            return Err("a plan for several systems cannot be merged again".to_owned());
        }
        unify_held_types(&mut plans)?;
        let first = plans.first().ok_or("there is no plan to merge")?;
        let mut merged = Self {
            crate_name: first.crate_name.clone(),
            crate_ids: BTreeSet::new(),
            systems: Systems::new(),
            items: Vec::new(),
            own_allocator: Systems::new(),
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
            merged.own_allocator.extend(plan.own_allocator);
            let mut occurrences = BTreeMap::new();
            for item in plan.items {
                let names: Vec<_> = item.names().map(str::to_owned).collect();
                let key = (names, item.kind, item.answer.clone(), item.missing.clone());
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
    /// Leaves only what the bindings are made of. The sources for a native module could keep the items of two systems apart.
    pub(crate) fn forget_native(&mut self) {
        self.own_allocator.clear();
        for item in &mut self.items {
            if let Answer::Offered(offer) = &mut item.answer {
                offer
                    .bindings_mut()
                    .iter_mut()
                    .for_each(|binding| binding.native = None);
            }
        }
    }

    /// Leaves out the loops over types of which no script ever has a value.
    pub(crate) fn drop_useless_loops(&mut self) {
        let mut loops = BTreeMap::new();
        for (place, item) in self.items.iter_mut().enumerate() {
            if let Answer::Offered(Offer::Table(entries)) = &mut item.answer
                && let Some(entries) = entries.take()
            {
                loops.insert(place, entries);
            }
        }
        // The entries of one loop can be the only values of another type.
        loop {
            let held: BTreeSet<_> = self.held_types().keys().map(|of| of.path.clone()).collect();
            let (useful, others): (BTreeMap<_, _>, _) = mem::take(&mut loops)
                .into_iter()
                .partition(|(place, _)| held.contains(&self.items[*place].path));
            if useful.is_empty() {
                return;
            }
            for (place, entries) in useful {
                self.items[place].answer = Answer::Offered(Offer::Table(Some(entries)));
            }
            loops = others;
        }
    }

    /// The types of the values that scripts hold, with the systems where a function has them.
    pub(crate) fn held_types(&self) -> BTreeMap<&HeldType, Systems> {
        let mut held_types: BTreeMap<_, Systems> = BTreeMap::new();
        for item in &self.items {
            let Answer::Offered(offer) = &item.answer else {
                continue;
            };
            let types = offer.bindings().iter().flat_map(Binding::types);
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
                Answer::Offered(offer) => offer.bindings_mut(),
                Answer::NotAvailable(_) => &mut [],
            });
        let types = bindings.flat_map(Binding::types_mut);
        types.flat_map(|of| of.luau.held_mut())
    }
}

/// Each system can define a type somewhere else, as in a module of its own. To scripts, what has one path is one type.
/// But if one plan already has several types under a path, such as those of two versions of a crate, nothing says which of the
/// hidden ones belong together.
fn unify_held_types(plans: &mut [Plan]) -> Result<(), String> {
    let of_plans: Vec<_> = plans.iter().map(Plan::held_types).collect();
    let ambiguous = paths_of_several_types(&of_plans);
    let key = |of: &HeldType| {
        // A public path leads to one type on each system.
        let is_ambiguous = !of.hidden_on.is_empty() && ambiguous.contains(&of.path);
        let definitions = is_ambiguous.then(|| of.definitions.keys().cloned().collect::<Vec<_>>());
        (of.path.clone(), definitions)
    };
    let mut unified: BTreeMap<_, HeldType> = BTreeMap::new();
    for of in of_plans.iter().flat_map(BTreeMap::keys) {
        let before = unified.get(&key(of));
        if before.is_some_and(|before| before.parameters.len() != of.parameters.len()) {
            let path = &of.path;
            return Err(format!(
                "`{path}` does not have the same type parameters on all systems"
            ));
        }
        let add = |all: &mut HeldType| {
            all.hidden_on.extend(of.hidden_on.iter().cloned());
            all.copied_on.extend(of.copied_on.iter().cloned());
            for (definition, systems) in &of.definitions {
                let already = all.definitions.entry(definition.clone()).or_default();
                already.extend(systems.iter().cloned());
            }
        };
        let entry = unified.entry(key(of)).and_modify(add);
        entry.or_insert_with(|| (*of).clone());
    }
    for plan in plans {
        let held_types = plan.held_types().into_keys();
        let parameters = held_types.map(|of| {
            let unified = unified[&key(of)].parameters.clone();
            (of.path.clone(), (of.parameters.clone(), unified))
        });
        let parameters = parameters.collect();
        rename_in_loops(&mut plan.items, &parameters);
        for of in plan.each_held_type_mut() {
            *of = unified[&key(of)].clone();
        }
    }
    Ok(())
}

/// What a loop gives has the names that the type has for its parameters. For each path of a type, `parameters` has those of this plan and
/// those that take their place.
fn rename_in_loops(items: &mut [Item], parameters: &BTreeMap<String, (Vec<String>, Vec<String>)>) {
    for item in items {
        let Answer::Offered(Offer::Table(Some(Loop::Offered(entries)))) = &mut item.answer else {
            continue;
        };
        let Some((before, unified)) = parameters.get(&item.path) else {
            continue;
        };
        for name in entries.result.luau.chosen_mut() {
            if let Some(place) = before.iter().position(|other| other == name) {
                name.clone_from(&unified[place]);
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
