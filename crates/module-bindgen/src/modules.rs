//! Finds out what each module offers, as Rust resolves names.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use rustdoc_types::{Item, ItemEnum, ItemKind, StructKind, Use, VariantKind, Visibility};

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
    let mut is_complete = false;
    while !is_complete {
        is_complete = true;
        for update in brought_by_globs(&modules) {
            let importer = modules.entry(update.importer).or_default();
            is_complete &= !importer.add_from_glob(update.offer, update.route);
        }
    }
    modules
}

/// What a `*` brings to the module that it is in.
struct GlobUpdate {
    importer: Place,
    offer: (Name, Place),
    /// From the importer to there.
    route: Route,
}

fn brought_by_globs(modules: &BTreeMap<Place, Module>) -> Vec<GlobUpdate> {
    let mut updates = Vec::new();
    for (&importer, module) in modules {
        for (from, route) in &module.globs {
            // `read_modules` has read every module that a `*` leads to.
            let offers = modules[from].offers.iter();
            updates.extend(offers.map(|(offer, next)| GlobUpdate {
                importer,
                offer: offer.clone(),
                route: route.join(next),
            }));
        }
    }
    updates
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
        if has_constructor(&crates.item(target).inner) {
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

    /// Takes in what a `*` brings. Returns whether anything has changed.
    fn add_from_glob(&mut self, offer: (Name, Place), route: Route) -> bool {
        if self.own_names.contains(&offer.0) {
            return false;
        }
        match self.offers.entry(offer) {
            Entry::Vacant(entry) => {
                entry.insert(route);
                true
            }
            Entry::Occupied(mut known) => known.get_mut().merge(&route),
        }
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

/// Whether an item takes its name as a value too, as in `struct Meters(f64)`.
fn has_constructor(item: &ItemEnum) -> bool {
    match item {
        ItemEnum::Struct(item) => !matches!(item.kind, StructKind::Plain { .. }),
        ItemEnum::Variant(item) => !matches!(item.kind, VariantKind::Struct { .. }),
        _ => false,
    }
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
