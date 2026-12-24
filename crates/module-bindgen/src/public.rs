//! Finds the public items of a crate, and the paths to them.

use std::{
    collections::{BTreeMap, btree_map::Entry},
    error::Error,
};

use rustdoc_types::{ItemEnum, ItemKind};

use crate::{
    crates::{Crates, Place, members},
    judge::{Cause, Question, Rustc},
    modules::{Module, is_module, is_public, read_modules},
    plan::{Location, Never},
    route::Route,
};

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

pub fn public_items(
    crates: &Crates,
    rustc: &Rustc,
) -> Result<BTreeMap<Place, Found>, Box<dyn Error>> {
    let mut search = Search {
        crates,
        rustc,
        modules: read_modules(crates),
        found: BTreeMap::new(),
    };
    let entered = search.enter_modules()?;
    search.add_items(&entered)?;
    // A variant can be in a module and in its enum, so what is inside a variant comes last.
    search.add_members(|item| !matches!(item, ItemEnum::Variant(_)));
    search.add_members(|item| matches!(item, ItemEnum::Variant(_)));
    Ok(search.found)
}

struct Search<'a> {
    crates: &'a Crates,
    rustc: &'a Rustc<'a>,
    modules: BTreeMap<Place, Module>,
    found: BTreeMap<Place, Found>,
}

impl Search<'_> {
    /// Enters each module once, by its best path, so what is inside is found under that one only. The
    /// other paths to the module itself are kept too.
    fn enter_modules(&mut self) -> Result<BTreeMap<Place, Route>, Box<dyn Error>> {
        let root = self.crates.root();
        let to_root = Route::default()
            .step(self.crates.name())
            .pass(self.crates.item(root));
        let mut ahead = vec![(root, to_root)];
        let mut entered = BTreeMap::new();
        while let Some(nearest) = ahead.iter().map(|(_, route)| route.distance()).min() {
            let is_next = |(_, route): &(Place, Route)| route.distance() == nearest;
            let (next, further): (Vec<_>, Vec<_>) = ahead.into_iter().partition(is_next);
            ahead = further;
            let mut next = self.judge(next)?;
            next.sort_by(|(_, a), (_, b)| a.rank().cmp(&b.rank()));
            for (place, route) in next {
                if route.distance() > nearest {
                    // rustc has refused it, so a longer path can be better.
                    ahead.push((place, route));
                    continue;
                }
                if let Entry::Vacant(entry) = entered.entry(place) {
                    entry.insert(route.clone());
                    // `read_modules` has read every module that a name leads to.
                    let offers = self.modules[&place].offers.iter();
                    let offers = offers.filter(|((_, target), _)| is_module(self.crates, *target));
                    ahead.extend(offers.map(|((_, target), next)| (*target, route.join(next))));
                }
                self.add(place, route, Owner::Other);
            }
        }
        Ok(entered)
    }

    /// Adds what the modules offer besides modules.
    fn add_items(&mut self, entered: &BTreeMap<Place, Route>) -> Result<(), Box<dyn Error>> {
        let mut items = Vec::new();
        for (module, route) in entered {
            // Only modules that `read_modules` has read were entered.
            for ((_, target), next) in &self.modules[module].offers {
                if is_module(self.crates, *target) {
                    continue;
                }
                let mut route = route.join(next);
                if next.listed_only && self.crates.kind(*target) == Some(ItemKind::Primitive) {
                    // It has its name everywhere, not only in this module.
                    route.segments.clone_from(&next.segments);
                }
                items.push((*target, route));
            }
        }
        for (place, route) in self.judge(items)? {
            self.add(place, route, Owner::Other);
        }
        Ok(())
    }

    /// Asks rustc which of these paths another crate can use, and notes what it says. The compiled crate
    /// need not have all that is documented, for example, or two `*` bring one name.
    fn judge(&self, routes: Vec<(Place, Route)>) -> Result<Vec<(Place, Route)>, Box<dyn Error>> {
        // Unstable ways are open too: rustc lets some of what is in an unstable module through.
        let is_open = |(_, route): &(Place, Route)| route.refused.is_none() && !route.listed_only;
        let (open, mut judged): (Vec<_>, Vec<_>) = routes.into_iter().partition(is_open);
        let question = |(place, route): &(Place, Route)| match &self.crates.item(*place).inner {
            ItemEnum::Primitive(primitive) => {
                Question::primitive(&route.location(), &primitive.name)
            }
            _ => Question::path(&route.location(), self.crates.kind(*place)),
        };
        let accepted = self
            .rustc
            .settle(open, question, |(place, mut route), refusal| {
                if let Some(reexport) = route.guessed_by.take() {
                    // The name is that of another type, and rustdoc does not tell which.
                    return Some((reexport, route));
                }
                match refusal.cause {
                    Cause::Path(Never::Unstable { feature }) => route.unstable = Some(feature),
                    // rustc has found the path and only refuses this use of it, such as of a generic type
                    // without arguments. So the path is free.
                    Cause::Other(_) => route.unstable = None,
                    cause => route.refused = Some(cause),
                }
                judged.push((place, route));
                None
            })?;
        judged.extend(accepted.into_iter().map(|(place, mut route)| {
            route.unstable = None;
            (place, route)
        }));
        Ok(judged)
    }

    fn add(&mut self, place: Place, route: Route, owner: Owner) {
        let routes = Vec::new();
        let found = self.found.entry(place).or_insert(Found { routes, owner });
        let better = |other: &Route| other.rank() < route.rank();
        let position = found.routes.partition_point(better);
        found.routes.insert(position, route);
    }

    /// Adds what is inside the types, variants and traits that `is_next` selects of those found.
    fn add_members(&mut self, is_next: impl Fn(&ItemEnum) -> bool) {
        let found = self.found.iter();
        let next = found.filter(|&(&place, _)| is_next(&self.crates.item(place).inner));
        let next = next.map(|(&place, found)| (place, found.best_route().clone()));
        for (container, route) in next.collect::<Vec<_>>() {
            for described in self.crates.every_place(container) {
                self.add_members_of(described, &route);
            }
        }
    }

    fn add_members_of(&mut self, container: Place, route: &Route) {
        let item = self.crates.item(container);
        let name = item.name.as_deref().unwrap_or_default();
        let owner = match item.inner {
            ItemEnum::Trait(_) => Owner::Trait,
            _ => Owner::Other,
        };
        let members = members(&item.inner);
        for id in members.own {
            self.add_member(Place { id, ..container }, route, owner);
        }
        for &id in members.implementations {
            let block = Place { id, ..container };
            let item = self.crates.item(block);
            // Only a primitive type has `impl` blocks in more than one crate.
            if let ItemEnum::Impl(implementation) = &item.inner
                && implementation.trait_.is_none()
                && self
                    .crates
                    .should_include_primitive_impl(container.krate, name, item)
            {
                let route = route.clone().pass(item);
                for &id in &implementation.items {
                    self.add_member(
                        Place { id, ..container },
                        &route,
                        Owner::Implementation(block),
                    );
                }
            }
        }
    }

    fn add_member(&mut self, member: Place, route: &Route, owner: Owner) {
        let item = self.crates.item(member);
        if let Some(name) = item.name.as_deref().filter(|_| is_public(item)) {
            self.add(member, route.clone().step(name).pass(item), owner);
        }
    }
}

impl Found {
    pub fn best_route(&self) -> &Route {
        &self.routes[0]
    }

    /// The ways that a script could use as well as the best one, which is the first.
    pub fn best_routes(&self) -> impl Iterator<Item = &Route> {
        let best = self.best_route().obstacle();
        let routes = self.routes.iter();
        routes.take_while(move |route| route.obstacle() == best)
    }

    pub fn locations(&self) -> impl Iterator<Item = Location> {
        self.best_routes().map(Route::location)
    }
}
