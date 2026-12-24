//! Finds the public items of a crate, and the paths to them.

use std::{
    collections::{BTreeMap, HashSet, btree_map::Entry},
    error::Error,
};

use rustdoc_types::{ItemEnum, ItemKind};

use crate::{
    crates::{Crates, Place, members},
    judge::{Question, Rustc},
    modules::{Module, is_module, is_public, read_modules},
    plan::Location,
    route::{Obstacle, Route},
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
    let met = conditions_met(crates, rustc)?;
    let mut search = Search {
        crates,
        rustc,
        modules: read_modules(crates, &met),
        met,
        found: BTreeMap::new(),
    };
    let entered = search.enter_modules()?;
    search.add_items(&entered)?;
    // A variant can be in a module and in its enum, so what is inside a variant comes last.
    search.add_members(|item| !matches!(item, ItemEnum::Variant(_)));
    search.add_members(|item| matches!(item, ItemEnum::Variant(_)));
    Ok(search.found)
}

/// The conditions that hold here. rustc cannot read all that rustdoc writes, such as `1.0.0` for
/// `version("1.0")`, and such a condition counts as one that does not hold.
fn conditions_met<'a>(
    crates: &'a Crates,
    rustc: &Rustc,
) -> Result<HashSet<&'a str>, Box<dyn Error>> {
    let conditions = crates.conditions().into_iter().collect();
    let question = |condition: &&str| Question::condition(condition);
    let met = rustc.settle(conditions, question, |_, _| None)?;
    Ok(met.into_iter().collect())
}

struct Search<'a> {
    crates: &'a Crates,
    rustc: &'a Rustc<'a>,
    /// The conditions that hold here.
    met: HashSet<&'a str>,
    modules: BTreeMap<Place, Module>,
    found: BTreeMap<Place, Found>,
}

impl Search<'_> {
    /// Enters each module once, by its best path, and finds every path to a module on the way.
    fn enter_modules(&mut self) -> Result<BTreeMap<Place, Route>, Box<dyn Error>> {
        let root = self.crates.root();
        let to_root = Route::default()
            .step(self.crates.name())
            .pass(self.crates.item(root), &self.met);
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

    /// Asks rustc which of these paths another crate can use, and notes it in the others. Two `*` can
    /// bring one name, for example, or the crate keeps an item of that name for itself.
    fn judge(&self, routes: Vec<(Place, Route)>) -> Result<Vec<(Place, Route)>, Box<dyn Error>> {
        let is_open = |(_, route): &(Place, Route)| route.obstacle() == Obstacle::None;
        let (open, mut judged): (Vec<_>, Vec<_>) = routes.into_iter().partition(is_open);
        let question = |(place, route): &(Place, Route)| {
            Question::path(&route.location(), &self.crates.item(*place).inner)
        };
        let accepted = self
            .rustc
            .settle(open, question, |(place, mut route), refusal| {
                route.refused = Some(refusal.reason);
                judged.push((place, route));
                None
            })?;
        judged.extend(accepted);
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
                && self.crates.is_told_by(container.krate, name, item)
            {
                let route = route.clone().pass(item, &self.met);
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
            self.add(
                member,
                route.clone().step(name).pass(item, &self.met),
                owner,
            );
        }
    }
}

impl Found {
    pub fn best_route(&self) -> &Route {
        &self.routes[0]
    }

    /// The paths that a script could use as well as the best one, which is the first.
    pub fn locations(&self) -> impl Iterator<Item = Location> {
        let best = self.best_route().obstacle();
        let routes = self.routes.iter();
        routes
            .take_while(move |route| route.obstacle() == best)
            .map(Route::location)
    }
}
