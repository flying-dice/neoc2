//! Finds every public item of a crate, and the paths that lead to it.

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    mem,
};

use rustdoc_types::{Item, ItemEnum, ItemKind, Visibility};

use crate::{
    crates::{Crates, Place, cfg_conditions, members, unstable_feature},
    judge::{Part, Question, Rustc, Usage},
    plan::Location,
};

/// A way to an item.
#[derive(Clone)]
pub struct Route {
    segments: Vec<String>,
    /// The item is there, but no path leads to it: rustdoc lists primitive types in the root of a
    /// crate, and what a `*` brings can be unknown.
    listed_only: bool,
    /// The first unstable feature that is needed on the way.
    pub unstable: Option<String>,
    /// Whether the conditions of the path do not hold here, so that rustc cannot see it.
    pub is_elsewhere: bool,
    /// Why rustc refuses the path.
    pub refused: Option<String>,
    only_on: Vec<String>,
}

/// What a public item is in.
#[derive(Clone, Copy)]
pub enum Owner {
    Trait,
    Implementation(Place),
    /// A module, or the type of a field or a variant.
    Other,
}

pub struct Found {
    /// Never empty, and the best is the first.
    routes: Vec<Route>,
    pub owner: Owner,
}

/// Rust keeps types, values and macros apart: one name can stand for one of each.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Namespace {
    Types,
    Values,
    Macros,
}

type Names = BTreeSet<(String, Namespace)>;

pub fn public_items(
    crates: &Crates,
    rustc: &Rustc,
) -> Result<BTreeMap<Place, Found>, Box<dyn Error>> {
    let mut search = Search {
        crates,
        found: BTreeMap::new(),
        entered: Vec::new(),
        globs: Vec::new(),
    };
    let start = Route {
        segments: Vec::new(),
        listed_only: false,
        unstable: None,
        is_elsewhere: false,
        refused: None,
        only_on: Vec::new(),
    };
    let root = crates.root();
    search.add_named(root, start.step(crates.name(), &[crates.item(root)]));
    search.check_paths(rustc)?;

    let best = |(&place, found): (&Place, &Found)| (place, found.best_route().clone());
    let in_modules: Vec<_> = search.found.iter().map(best).collect();
    for (place, route) in in_modules {
        search.add_members(place, &route);
    }
    // A variant can be in a module too, by `use`.
    search.found.values_mut().for_each(Found::sort_routes);
    Ok(search.found)
}

impl Found {
    pub fn best_route(&self) -> &Route {
        &self.routes[0]
    }

    /// The paths that a script could use as well as the best one, which is the first.
    pub fn locations(&self) -> impl Iterator<Item = Location> {
        let best = self.best_route().obstacles();
        let routes = self.routes.iter();
        routes
            .take_while(move |route| route.obstacles() == best)
            .map(Route::location)
    }

    fn sort_routes(&mut self) {
        self.routes.sort_by(|a, b| a.rank().cmp(&b.rank()));
        // The first of those with one path is without a condition, if there is one.
        self.routes.dedup_by(|other, kept| {
            other.segments == kept.segments
                && (kept.only_on.is_empty() || other.only_on == kept.only_on)
        });
    }
}

struct Search<'a> {
    crates: &'a Crates,
    found: BTreeMap<Place, Found>,
    /// The modules that the current path names. A module can offer one that it is in, and going in
    /// again would only find longer paths to the same.
    entered: Vec<Place>,
    /// The module that the current path ends with, and those that `*` led to from there.
    globs: Vec<Place>,
}

impl Search<'_> {
    fn add(&mut self, place: Place, route: Route, owner: Owner) {
        let found = self.found.entry(place).or_insert(Found {
            routes: Vec::new(),
            owner,
        });
        found.routes.push(route);
    }

    /// Adds what a name in a module leads to, with what is inside if it is a module too.
    fn add_named(&mut self, place: Place, route: Route) {
        if !self.entered.contains(&place) {
            self.entered.push(place);
            let around = mem::replace(&mut self.globs, vec![place]);
            self.add_module(place, &route, &Names::new());
            self.globs = around;
            self.entered.pop();
        }
        self.add(place, route, Owner::Other);
    }

    /// Adds what a module offers, without the names that are `hidden`: what a module names itself
    /// hides what it takes over with `*`.
    fn add_module(&mut self, module: Place, route: &Route, hidden: &Names) {
        let ItemEnum::Module(contents) = &self.crates.item(module).inner else {
            return;
        };
        let items = contents.items.iter().map(|&id| Place { id, ..module });
        let items = items.filter(|&place| is_public(self.crates.item(place)));
        let (globs, named): (Vec<_>, Vec<_>) = items.partition(|&place| {
            matches!(&self.crates.item(place).inner, ItemEnum::Use(reexport) if reexport.is_glob)
        });
        let mut taken = hidden.clone();
        for place in named {
            let Some(name) = self.crates.name_in_module(place) else {
                continue;
            };
            let target = self.crates.leads_to(place).unwrap_or(place);
            let names = namespaces(self.crates, target).iter();
            let names: Names = names.map(|&own| (name.to_owned(), own)).collect();
            if !names.is_disjoint(hidden) {
                continue;
            }
            taken.extend(names);
            let item = self.crates.item(place);
            let mut route = route.step(name, &[item, self.crates.item(target)]);
            if let ItemEnum::Primitive(_) = item.inner {
                route.segments = vec![name.to_owned()];
                route.listed_only = true;
            }
            self.add_named(target, route);
        }
        for glob in globs {
            self.add_glob(glob, route, &taken);
        }
    }

    fn add_glob(&mut self, glob: Place, route: &Route, hidden: &Names) {
        let reexport = self.crates.item(glob);
        let Some(target) = self.crates.leads_to(glob) else {
            let mut route = route.step("*", &[reexport]);
            route.listed_only = true;
            return self.add(glob, route, Owner::Other);
        };
        let mut route = route.clone();
        route.pass(reexport);
        if let ItemEnum::Enum(target_enum) = &self.crates.item(target).inner {
            for &id in &target_enum.variants {
                let variant = Place { id, ..target };
                let item = self.crates.item(variant);
                let name = item.name.clone().unwrap_or_default();
                if !hidden.contains(&(name.clone(), Namespace::Types)) {
                    self.add(variant, route.step(&name, &[item]), Owner::Other);
                }
            }
        } else if !self.globs.contains(&target) {
            self.globs.push(target);
            self.add_module(target, &route, hidden);
            self.globs.pop();
        }
    }

    /// Asks rustc which paths another crate can use, and puts the best route of each item first. Two
    /// `*` can bring one name, for example, or the crate keeps an item of that name for itself.
    fn check_paths(&mut self, rustc: &Rustc) -> Result<(), Box<dyn Error>> {
        self.found.values_mut().for_each(Found::sort_routes);
        let mut routes: Vec<(&mut Route, Usage)> = Vec::new();
        for (&place, found) in &mut self.found {
            let usage = match &self.crates.item(place).inner {
                ItemEnum::Module(_) => Usage::Module,
                ItemEnum::Primitive(primitive) => Usage::Primitive(&primitive.name),
                _ => Usage::Path,
            };
            let usable = found.routes.iter_mut();
            let usable = usable.filter(|route| route.unstable.is_none() && !route.listed_only);
            routes.extend(usable.map(|route| (route, usage)));
        }
        loop {
            let questions = routes.iter().map(|(route, usage)| Question {
                location: route.location(),
                usage: *usage,
            });
            let refusals = rustc.refusals(&questions.collect::<Vec<_>>())?;
            if refusals.is_empty() {
                break;
            }
            // From the last one, so that the positions of the others stay.
            for (position, refusal) in refusals.into_iter().rev() {
                let (route, _) = routes.remove(position);
                if refusal.part == Part::Conditions {
                    route.is_elsewhere = true;
                } else {
                    route.refused = Some(refusal.reason);
                }
            }
        }
        self.found.values_mut().for_each(Found::sort_routes);
        Ok(())
    }

    /// Adds what is inside a type or a trait.
    fn add_members(&mut self, container: Place, route: &Route) {
        let item = self.crates.item(container);
        let name = item.name.as_deref().unwrap_or_default();
        let owner = match item.inner {
            ItemEnum::Trait(_) => Owner::Trait,
            _ => Owner::Other,
        };
        for described in self.crates.every_place(container) {
            let krate = described.krate;
            let members = members(&self.crates.item(described).inner);
            for id in members.own {
                let member = Place { krate, id };
                if let Some(route) = self.add_member(member, route, &[], owner) {
                    self.add_fields(member, &route);
                }
            }
            for &id in members.implementations {
                let block = Place { krate, id };
                let item = self.crates.item(block);
                // Only a primitive type has `impl` blocks in more than one crate.
                if let ItemEnum::Impl(implementation) = &item.inner
                    && implementation.trait_.is_none()
                    && self.crates.is_told_by(krate, name, item)
                {
                    let owner = Owner::Implementation(block);
                    for &id in &implementation.items {
                        self.add_member(Place { krate, id }, route, &[item], owner);
                    }
                }
            }
        }
    }

    /// Adds the fields of a variant.
    fn add_fields(&mut self, variant: Place, route: &Route) {
        if let item @ ItemEnum::Variant(_) = &self.crates.item(variant).inner {
            for id in members(item).own {
                self.add_member(Place { id, ..variant }, route, &[], Owner::Other);
            }
        }
    }

    /// Adds a part of what is at `route`, and gives its own route. `None` if it is not public.
    fn add_member(
        &mut self,
        member: Place,
        route: &Route,
        around: &[&Item],
        owner: Owner,
    ) -> Option<Route> {
        let item = self.crates.item(member);
        let name = item.name.as_deref().filter(|_| is_public(item))?;
        let mut route = route.step(name, around);
        route.pass(item);
        self.add(member, route.clone(), owner);
        Some(route)
    }
}

impl Route {
    fn location(&self) -> Location {
        Location {
            path: self.segments.join("::"),
            only_on: self.only_on.clone(),
        }
    }

    /// The key to sort by, so that the way to use comes first: one that works, then the shortest.
    fn rank(&self) -> ([bool; 4], usize, &[String], &[String]) {
        let length = self.segments.len();
        (self.obstacles(), length, &self.segments, &self.only_on)
    }

    /// What keeps a script from this way, the worst first.
    fn obstacles(&self) -> [bool; 4] {
        [
            self.unstable.is_some(),
            self.refused.is_some(),
            self.is_elsewhere,
            self.listed_only,
        ]
    }

    fn step(&self, name: &str, through: &[&Item]) -> Self {
        let mut route = self.clone();
        route.segments.push(name.to_owned());
        for item in through {
            route.pass(item);
        }
        route
    }

    fn pass(&mut self, item: &Item) {
        if self.unstable.is_none() {
            self.unstable = unstable_feature(item).map(str::to_owned);
        }
        for condition in cfg_conditions(item) {
            if !self.only_on.iter().any(|known| known == condition) {
                self.only_on.push(condition.to_owned());
            }
        }
    }
}

/// Whether other crates can use an item, if they can use what it is in. Variants and the items of
/// a trait have no visibility of their own.
pub fn is_public(item: &Item) -> bool {
    matches!(item.visibility, Visibility::Public | Visibility::Default)
}

/// Where an item takes its name. A `use` that no file explains can take it everywhere. A unit struct
/// takes it as a value too, but rustc notices that.
pub fn namespaces(crates: &Crates, place: Place) -> &'static [Namespace] {
    use Namespace::{Macros, Types, Values};
    let kind = match &crates.item(place).inner {
        ItemEnum::Use(reexport) => {
            let Some(id) = reexport.id else {
                return &[Types]; // It leads to a primitive type.
            };
            match crates.summary(place.krate, id) {
                Some(summary) => summary.kind,
                None => return &[Types, Values, Macros],
            }
        }
        item => item.item_kind(),
    };
    match kind {
        ItemKind::Function | ItemKind::Constant | ItemKind::Static => &[Values],
        ItemKind::Macro | ItemKind::ProcAttribute | ItemKind::ProcDerive => &[Macros],
        _ => &[Types],
    }
}
