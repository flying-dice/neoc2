//! Finds out what each module offers, as Rust resolves names.

use std::collections::{BTreeMap, BTreeSet};

use rustdoc_types::{
    Attribute, Id, Item, ItemEnum, ItemKind, StructKind, Use, VariantKind, Visibility,
};

use crate::{
    crates::{Crates, Place},
    route::Route,
};

/// Rust keeps types, values and macros apart: one name can stand for one of each.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Namespace {
    Types,
    Values,
    Macros,
    /// rustdoc does not tell the kind of what a `use` brings. So that hides nothing which a `*` brings.
    Unknown,
}

/// A name in a module, or `*` for all that an unknown module brings.
type Name = (String, Namespace);

/// A module, or an enum that a `*` leads to.
#[derive(Default)]
pub struct Module {
    /// What it names itself, for others or not. This hides what its `*` bring.
    own_names: BTreeSet<Name>,
    /// Where each name leads, those that its `*` bring included, and the route from the module to there.
    pub offers: BTreeMap<(Name, Place), Route>,
    /// Where its `*` lead.
    globs: Vec<(Place, Route)>,
}

/// The root, and all modules that names and `*` lead to from there.
pub fn read_modules(crates: &Crates) -> BTreeMap<Place, Module> {
    let mut modules: BTreeMap<Place, Module> = BTreeMap::new();
    let mut ahead = vec![crates.root()];
    while let Some(place) = ahead.pop() {
        if modules.contains_key(&place) {
            continue;
        }
        let module = Module::read(crates, place);
        let targets = module.offers.keys().map(|&(_, target)| target);
        ahead.extend(targets.filter(|&target| is_module(crates, target)));
        ahead.extend(module.globs.iter().map(|&(target, _)| target));
        modules.insert(place, module);
    }
    // One `*` can bring what another one brings to the module that it leads to.
    let places: Vec<Place> = modules.keys().copied().collect();
    let mut has_changed = true;
    while has_changed {
        has_changed = false;
        for &place in &places {
            // It is not in the map while it reads the others.
            let mut module = modules.remove(&place).unwrap_or_default();
            has_changed |= module.add_from_globs(&modules);
            modules.insert(place, module);
        }
    }
    modules
}

impl Module {
    /// What it names itself. What its `*` bring is not there yet.
    fn read(crates: &Crates, place: Place) -> Self {
        let mut module = Self::default();
        let ids = match &crates.item(place).inner {
            ItemEnum::Module(module) => &module.items[..],
            ItemEnum::Enum(item) => &item.variants,
            _ => &[],
        };
        for &id in ids {
            let place = Place { id, ..place };
            let item = crates.item(place);
            if let ItemEnum::Use(Use { is_glob: true, .. }) = item.inner {
                // rustdoc only has the public ones, even if it was asked for private items.
                module.add_glob(crates, place);
            } else if let Some(name) = crates.name_in_module(place) {
                module.add_own(crates, place, name);
            }
        }
        module
    }

    fn add_glob(&mut self, crates: &Crates, place: Place) {
        let route = Route::default();
        let item = crates.item(place);
        if let Some(target) = crates.leads_to(place) {
            self.globs.push((target, route.pass(item)));
        } else {
            let mut route = route.step("*").pass(item);
            route.listed_only = true;
            let name = ("*".to_owned(), Namespace::Types);
            self.offers.insert((name, place), route);
        }
    }

    /// Adds what has a name here. A private item is not offered, but it hides what a `*` brings too.
    fn add_own(&mut self, crates: &Crates, place: Place, name: &str) {
        let item = crates.item(place);
        let target = crates.leads_to(place).unwrap_or(place);
        let own_name = (name.to_owned(), namespace(crates, target));
        let is_primitive = matches!(item.inner, ItemEnum::Primitive(_));
        if !is_primitive {
            self.own_names.insert(own_name.clone());
        }
        if has_constructor(crates, target, target != place) {
            self.own_names.insert((name.to_owned(), Namespace::Values));
        }
        if is_public(item) {
            let route = Route::default().step(name).pass(item);
            let mut route = route.pass(crates.item(target));
            route.listed_only = is_primitive;
            if target != place
                && let ItemEnum::Use(Use { id: None, .. }) = item.inner
            {
                route.guessed_by = Some(place);
            }
            self.offers.insert((own_name, target), route);
        }
    }

    /// Takes in what its `*` bring. Returns whether anything has changed.
    fn add_from_globs(&mut self, others: &BTreeMap<Place, Self>) -> bool {
        let mut has_changed = false;
        for (from, route) in &self.globs {
            // A `*` that leads to the module itself brings nothing.
            let offers = others.get(from).into_iter().flat_map(|other| &other.offers);
            for (offer, next) in offers.filter(|((name, _), _)| !self.own_names.contains(name)) {
                let route = route.join(next);
                if let Some(known) = self.offers.get_mut(offer) {
                    has_changed |= known.merge(&route);
                } else {
                    self.offers.insert(offer.clone(), route);
                    has_changed = true;
                }
            }
        }
        has_changed
    }
}

pub fn is_module(crates: &Crates, place: Place) -> bool {
    matches!(crates.item(place).inner, ItemEnum::Module(_))
}

/// Whether other crates can use an item, if they can use what it is in. Variants and the items of
/// a trait have no visibility of their own.
pub fn is_public(item: &Item) -> bool {
    matches!(item.visibility, Visibility::Public | Visibility::Default)
}

/// Whether an item surely takes its name as a value too, as in `struct Meters(f64)`. A `use` only brings a
/// constructor that can be used there. In doubt, rustc is asked whether the path leads to what a `*` brings.
fn has_constructor(crates: &Crates, place: Place, is_brought: bool) -> bool {
    let item = crates.item(place);
    let fields: &[Option<Id>] = match &item.inner {
        ItemEnum::Struct(item) => match &item.kind {
            StructKind::Unit => &[],
            StructKind::Tuple(fields) => fields,
            StructKind::Plain { .. } => return false,
        },
        ItemEnum::Variant(item) => match &item.kind {
            VariantKind::Plain => &[],
            VariantKind::Tuple(fields) => fields,
            VariantKind::Struct { .. } => return false,
        },
        _ => return false,
    };
    // rustdoc only names a private field if it was asked for private items.
    let is_open = |id: Id| is_public(crates.item(Place { id, ..place }));
    let is_for_all = fields.iter().all(|field| field.is_some_and(is_open));
    !is_brought || is_for_all && !item.attrs.contains(&Attribute::NonExhaustive)
}

/// Where an item takes its name.
pub fn namespace(crates: &Crates, place: Place) -> Namespace {
    match crates.kind(place) {
        // A field has no name of this sort. It is in a value.
        Some(
            ItemKind::Function
            | ItemKind::Constant
            | ItemKind::AssocConst
            | ItemKind::Static
            | ItemKind::StructField,
        ) => Namespace::Values,
        Some(ItemKind::Macro | ItemKind::ProcAttribute | ItemKind::ProcDerive) => Namespace::Macros,
        Some(_) => Namespace::Types,
        None => Namespace::Unknown,
    }
}
