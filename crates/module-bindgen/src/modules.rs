//! Finds out what each module offers, as Rust resolves names.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rustdoc_types::{Item, ItemEnum, ItemKind, Visibility};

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
}

/// A name in a module, or `*` for all that an unknown module brings.
type Name = (String, Namespace);

/// A module, or an enum that a `*` leads to.
#[derive(Default)]
pub struct Module {
    /// What it names itself. This hides what its `*` bring.
    own_names: BTreeSet<Name>,
    /// Where each name leads, those that its `*` bring included, and the route from the module to there.
    pub offers: BTreeMap<(Name, Place), Route>,
    /// Where its `*` lead.
    globs: Vec<(Place, Route)>,
}

/// The root, and all modules that names and `*` lead to from there.
pub fn read_modules(crates: &Crates, met: &HashSet<&str>) -> BTreeMap<Place, Module> {
    let mut modules: BTreeMap<Place, Module> = BTreeMap::new();
    let mut ahead = vec![crates.root()];
    while let Some(place) = ahead.pop() {
        if modules.contains_key(&place) {
            continue;
        }
        let module = Module::read(crates, place, met);
        let targets = module.offers.keys().map(|&(_, target)| target);
        ahead.extend(targets.filter(|&target| is_module(crates, target)));
        ahead.extend(module.globs.iter().map(|&(target, _)| target));
        modules.insert(place, module);
    }
    // One `*` can bring what another one brings to the module that it leads to.
    loop {
        let news = brought_by_globs(&modules);
        if news.is_empty() {
            return modules;
        }
        for (place, target, route) in news {
            let module = modules.entry(place).or_default();
            module.offers.insert(target, route);
        }
    }
}

/// What the `*` of each module bring that it does not offer yet, or not by such a good route.
fn brought_by_globs(modules: &BTreeMap<Place, Module>) -> Vec<(Place, (Name, Place), Route)> {
    let mut news = Vec::new();
    for (&place, module) in modules {
        for (from, route) in &module.globs {
            for (target, next) in &modules[from].offers {
                let route = route.join(next);
                let known = module.offers.get(target);
                if !module.own_names.contains(&target.0)
                    && known.is_none_or(|known| route.rank() < known.rank())
                {
                    news.push((place, target.clone(), route));
                }
            }
        }
    }
    news
}

impl Module {
    /// What it names itself. What its `*` bring is not there yet.
    fn read(crates: &Crates, place: Place, met: &HashSet<&str>) -> Self {
        let mut module = Self::default();
        let ids = match &crates.item(place).inner {
            ItemEnum::Module(module) => &module.items[..],
            ItemEnum::Enum(item) => &item.variants,
            _ => &[],
        };
        for &id in ids {
            let place = Place { id, ..place };
            let item = crates.item(place);
            if !is_public(item) {
                continue;
            }
            let leads_to = crates.leads_to(place);
            let target = leads_to.unwrap_or(place);
            if let ItemEnum::Use(reexport) = &item.inner
                && reexport.is_glob
            {
                if leads_to.is_some() {
                    module
                        .globs
                        .push((target, Route::default().pass(item, met)));
                } else {
                    let mut route = Route::default().step("*").pass(item, met);
                    route.listed_only = true;
                    let name = ("*".to_owned(), Namespace::Types);
                    module.offers.insert((name, target), route);
                }
            } else if let Some(name) = crates.name_in_module(place) {
                let route = Route::default().step(name).pass(item, met);
                let mut route = route.pass(crates.item(target), met);
                let name = (name.to_owned(), namespace(crates, target));
                if let ItemEnum::Primitive(_) = item.inner {
                    route.listed_only = true;
                } else {
                    module.own_names.insert(name.clone());
                }
                module.offers.insert((name, target), route);
            }
        }
        module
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

/// Where an item takes its name. A unit struct takes it as a value too, but rustc notices that.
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
        // It can be anything. rustc notices when a type or a module is another one than we think, but not
        // when a function is another one with the same signature.
        None => Namespace::Values,
    }
}
