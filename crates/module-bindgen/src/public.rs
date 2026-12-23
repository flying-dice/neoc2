//! Finds every public item of a crate, and the paths that lead to it.

use std::collections::{BTreeMap, BTreeSet};

use rustdoc_types::{Attribute, Id, Item, ItemEnum, ItemKind, StructKind, VariantKind, Visibility};

use crate::{
    crates::{Crates, Place, unstable_feature},
    plan::Location,
};

/// A way to an item.
#[derive(Clone)]
pub struct Route {
    segments: Vec<String>,
    /// rustdoc lists primitive types in the root of a crate, but no path leads there.
    listed_only: bool,
    /// The first unstable feature that is needed on the way.
    pub unstable: Option<String>,
    only_on: Vec<String>,
}

/// What a public item is in.
#[derive(Clone, Copy)]
pub enum Owner {
    Module,
    Type,
    Implementation(Place),
    Trait,
}

pub struct Found {
    /// Never empty, and the best is the first.
    pub routes: Vec<Route>,
    pub owner: Owner,
}

/// Rust keeps types, values and macros apart: one name can stand for one of each.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Namespace {
    Types,
    Values,
    Macros,
}

type Names = BTreeSet<(String, Namespace)>;

pub fn public_items(crates: &Crates) -> BTreeMap<Place, Found> {
    let mut search = Search {
        crates,
        found: BTreeMap::new(),
        inside: Vec::new(),
    };
    let root = crates.root();
    let start = Route {
        segments: Vec::new(),
        listed_only: false,
        unstable: None,
        only_on: Vec::new(),
    };
    let item = crates.item(root);
    let name = item.name.as_deref().unwrap_or_default();
    search.add(root, start.step(name, &[item]), Owner::Module);

    let mut in_modules = Vec::new();
    for (&place, found) in &mut search.found {
        found.sort_routes();
        in_modules.push((place, found.routes[0].clone()));
    }
    for (place, route) in in_modules {
        search.add_members(place, &route);
    }
    // A variant can be in a module too, by `use`.
    search.found.values_mut().for_each(Found::sort_routes);
    search.found
}

impl Found {
    fn sort_routes(&mut self) {
        self.routes.sort_by(|a, b| a.rank().cmp(&b.rank()));
        self.routes.dedup_by(|a, b| a.segments == b.segments);
    }
}

struct Search<'a> {
    crates: &'a Crates,
    found: BTreeMap<Place, Found>,
    /// The modules around the current one, each with the names that were taken there. A module can
    /// offer one that it is in, and going in again would only find the same.
    inside: Vec<(Place, Names)>,
}

impl Search<'_> {
    fn add(&mut self, place: Place, route: Route, owner: Owner) {
        self.enter_module(place, &route, Names::new());
        let found = self.found.entry(place).or_insert(Found {
            routes: Vec::new(),
            owner,
        });
        found.routes.push(route);
    }

    fn enter_module(&mut self, module: Place, route: &Route, taken: Names) {
        let step = (module, taken);
        if !self.inside.contains(&step) {
            self.inside.push(step.clone());
            self.add_module(module, route, &step.1);
            self.inside.pop();
        }
    }

    /// Adds what a module offers, without the names that are `taken`: what a module declares hides
    /// what it takes over with `*`.
    fn add_module(&mut self, module: Place, route: &Route, taken: &Names) {
        let ItemEnum::Module(contents) = &self.crates.item(module).inner else {
            return;
        };
        let mut declared = taken.clone();
        let mut globs = Vec::new();
        for &id in &contents.items {
            let place = Place {
                krate: module.krate,
                id,
            };
            let item = self.crates.item(place);
            if item.visibility != Visibility::Public {
                continue;
            }
            let (name, target) = match &item.inner {
                ItemEnum::Use(reexport) => {
                    let target = self.crates.reexported(module.krate, reexport);
                    if reexport.is_glob {
                        globs.push((place, target));
                        continue;
                    }
                    (&reexport.name, target.unwrap_or(place))
                }
                ItemEnum::ExternCrate { name, rename } => {
                    let target = self.crates.named(name);
                    (rename.as_ref().unwrap_or(name), target.unwrap_or(place))
                }
                ItemEnum::Primitive(primitive) => {
                    let first = self.crates.primitive(&primitive.name);
                    (&primitive.name, first.unwrap_or(place))
                }
                _ => match &item.name {
                    Some(name) => (name, place),
                    None => continue, // An `impl` has no name.
                },
            };
            let target_item = self.crates.item(target);
            let full_name = (name.clone(), namespace(target_item.inner.item_kind()));
            if !taken.contains(&full_name) {
                let route = match item.inner {
                    ItemEnum::Primitive(_) => route.listed(name),
                    _ => route.step(name, &[item, target_item]),
                };
                self.add(target, route, Owner::Module);
            }
            declared.insert(full_name);
        }
        for (reexport, target) in globs {
            self.add_glob(reexport, target, route, &declared);
        }
    }

    fn add_glob(&mut self, reexport: Place, target: Option<Place>, route: &Route, taken: &Names) {
        let item = self.crates.item(reexport);
        let Some(target) = target else {
            return self.add(reexport, route.step("*", &[item]), Owner::Module);
        };
        let mut route = route.clone();
        route.pass(item);
        if let ItemEnum::Enum(target_enum) = &self.crates.item(target).inner {
            for &id in &target_enum.variants {
                let variant = Place {
                    krate: target.krate,
                    id,
                };
                let item = self.crates.item(variant);
                let name = item.name.clone().unwrap_or_default();
                if !taken.contains(&(name.clone(), Namespace::Types)) {
                    self.add(variant, route.step(&name, &[item]), Owner::Type);
                }
            }
        } else {
            self.enter_module(target, &route, taken.clone());
        }
    }

    /// Adds what is inside a type or a trait.
    fn add_members(&mut self, place: Place, route: &Route) {
        for Place { krate, id } in self.crates.every_place(place) {
            let (members, implementations) = members(&self.crates.item(Place { krate, id }).inner);
            let owner = match self.crates.item(place).inner {
                ItemEnum::Trait(_) => Owner::Trait,
                _ => Owner::Type,
            };
            for id in members {
                self.add_member(Place { krate, id }, route, &[], owner);
            }
            for &id in implementations {
                let place = Place { krate, id };
                let item = self.crates.item(place);
                if let ItemEnum::Impl(implementation) = &item.inner
                    && implementation.trait_.is_none()
                    && item.crate_id == 0
                {
                    for &id in &implementation.items {
                        let owner = Owner::Implementation(place);
                        self.add_member(Place { krate, id }, route, &[item], owner);
                    }
                }
            }
        }
    }

    fn add_member(&mut self, place: Place, route: &Route, around: &[&Item], owner: Owner) {
        let item = self.crates.item(place);
        let name = item.name.as_deref().unwrap_or_default();
        let mut route = route.step(name, around);
        route.pass(item);
        self.add_members(place, &route);
        self.add(place, route, owner);
    }
}

/// The fields, variants and items of a type or a trait, and its `impl` blocks.
pub fn members(item: &ItemEnum) -> (Vec<Id>, &[Id]) {
    match item {
        ItemEnum::Struct(item) => (
            match &item.kind {
                StructKind::Unit => Vec::new(),
                StructKind::Tuple(fields) => fields.iter().flatten().copied().collect(),
                StructKind::Plain { fields, .. } => fields.clone(),
            },
            &item.impls,
        ),
        ItemEnum::Union(item) => (item.fields.clone(), &item.impls),
        ItemEnum::Enum(item) => (item.variants.clone(), &item.impls),
        ItemEnum::Variant(item) => (
            match &item.kind {
                VariantKind::Plain => Vec::new(),
                VariantKind::Tuple(fields) => fields.iter().flatten().copied().collect(),
                VariantKind::Struct { fields, .. } => fields.clone(),
            },
            &[],
        ),
        ItemEnum::Trait(item) => (item.items.clone(), &[]),
        ItemEnum::Primitive(item) => (Vec::new(), &item.impls),
        _ => (Vec::new(), &[]),
    }
}

impl Route {
    pub fn location(&self) -> Location {
        Location {
            path: self.segments.join("::"),
            only_on: self.only_on.clone(),
        }
    }

    /// Whether a script could use this way as well as the other one.
    pub fn is_as_good_as(&self, other: &Self) -> bool {
        (self.unstable.is_some(), self.listed_only) <= (other.unstable.is_some(), other.listed_only)
    }

    /// Sorts the way to use first: one that works, then the shortest.
    fn rank(&self) -> (bool, bool, usize, &[String]) {
        let unstable = self.unstable.is_some();
        (
            unstable,
            self.listed_only,
            self.segments.len(),
            &self.segments,
        )
    }

    fn step(&self, name: &str, through: &[&Item]) -> Self {
        let mut route = self.clone();
        route.segments.push(name.to_owned());
        for item in through {
            route.pass(item);
        }
        route
    }

    fn listed(&self, name: &str) -> Self {
        Self {
            segments: vec![name.to_owned()],
            listed_only: true,
            ..self.clone()
        }
    }

    fn pass(&mut self, item: &Item) {
        if self.unstable.is_none() {
            self.unstable = unstable_feature(item).map(str::to_owned);
        }
        for attribute in &item.attrs {
            if let Attribute::Other(text) = attribute
                && let Some(text) = text.strip_prefix("#[doc(cfg(")
                && let Some(condition) = text.strip_suffix("))]")
                && !self.only_on.iter().any(|known| known == condition)
            {
                self.only_on.push(condition.to_owned());
            }
        }
    }
}

fn namespace(kind: ItemKind) -> Namespace {
    match kind {
        ItemKind::Function | ItemKind::Constant | ItemKind::Static => Namespace::Values,
        ItemKind::Macro | ItemKind::ProcAttribute | ItemKind::ProcDerive => Namespace::Macros,
        _ => Namespace::Types,
    }
}
