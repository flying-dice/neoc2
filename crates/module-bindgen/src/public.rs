//! Finds the public items of a crate, and the paths to them.

use std::{
    collections::{BTreeMap, btree_map::Entry},
    error::Error,
};

use rustdoc_types::{Id, ItemEnum, ItemKind, Use};

use crate::{
    crates::{Crates, Place, members},
    judge::{Cause, Question, Rustc},
    modules::{Module, is_module, is_public, read_modules},
    plan::{Location, Never},
    route::{Obstacle, Route},
};

/// The ways to a public item. Never empty, and the best is the first.
pub struct Found(Vec<Route>);

pub fn public_items(
    crates: &Crates,
    rustc: &Rustc,
) -> Result<BTreeMap<Place, Found>, Box<dyn Error>> {
    let question = |&(name, _): &(&str, Place)| Question::primitive(name, name);
    let primitives = rustc.settle(crates.primitives().collect(), question, |_, _| None)?;
    let mut search = Search {
        crates,
        rustc,
        primitives: primitives.into_iter().collect(),
        modules: read_modules(crates),
        found: BTreeMap::new(),
    };
    let entered = search.enter_modules()?;
    search.add_items(&entered)?;
    // A `use` can bring a variant to a module too, so its best path is only known after that in its enum.
    search.add_members(|item| !matches!(item, ItemEnum::Variant(_)))?;
    search.add_members(|item| matches!(item, ItemEnum::Variant(_)))?;
    Ok(search.found)
}

struct Search<'a> {
    crates: &'a Crates,
    rustc: &'a Rustc<'a>,
    /// Those that Rust source has a name for. It has none for `array` or `slice`, which only rustdoc calls so.
    primitives: BTreeMap<&'a str, Place>,
    modules: BTreeMap<Place, Module>,
    found: BTreeMap<Place, Found>,
}

impl Search<'_> {
    /// Enters each module once, by its best path, so what is inside is found under that one only. The
    /// other paths to the module itself are kept too.
    fn enter_modules(&mut self) -> Result<BTreeMap<Place, Route>, Box<dyn Error>> {
        let root = self.crates.root();
        let to_root = Route::default().step(self.crates.name());
        let to_root = to_root.pass(self.crates.item(root));
        let mut ahead = vec![(root, to_root)];
        let mut entered = BTreeMap::new();
        while let Some(lowest) = ahead.iter().map(|(_, route)| route.cost()).min() {
            let is_next = |(_, route): &(Place, Route)| route.cost() == lowest;
            let (next, further): (Vec<_>, Vec<_>) = ahead.into_iter().partition(is_next);
            ahead = further;
            let mut next = self.judge(next)?;
            next.sort_by(|(_, a), (_, b)| a.rank().cmp(&b.rank()));
            for (place, route) in next {
                if route.cost() > lowest {
                    // rustc has refused it, so a longer path can be better.
                    ahead.push((place, route));
                    continue;
                }
                // A known limit: something `#[doc(hidden)]` can have the path instead, and rustdoc does not tell. Then
                // rustc looks in that for what is inside, and a longer path to the module is not tried.
                if let Entry::Vacant(entry) = entered.entry(place) {
                    entry.insert(route.clone());
                    // `read_modules` has read every module that a name leads to.
                    let offers = self.modules[&place].offers.iter();
                    let offers = offers.filter(|((_, target), _)| is_module(self.crates, *target));
                    ahead.extend(offers.map(|((_, target), next)| (*target, route.join(next))));
                }
                self.add(place, route);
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
        self.find_primitives(&mut items)?;
        self.add_judged(items)
    }

    /// rustdoc does not tell which primitive type a `use` names. So rustc is asked about every one that a file
    /// describes.
    fn find_primitives(&self, items: &mut [(Place, Route)]) -> Result<(), Box<dyn Error>> {
        let mut asked = Vec::new();
        for (index, (place, route)) in items.iter().enumerate() {
            if let ItemEnum::Use(Use { id: None, .. }) = self.crates.item(*place).inner {
                let path = route.location().path;
                let names = self.primitives.keys();
                asked.extend(names.map(|&name| (index, path.clone(), name)));
            }
        }
        let question = |(_, path, name): &(usize, String, &str)| Question::primitive(path, name);
        for (index, _, name) in self.rustc.settle(asked, question, |_, _| None)? {
            items[index].0 = self.primitives[name];
        }
        Ok(())
    }

    fn add_judged(&mut self, routes: Vec<(Place, Route)>) -> Result<(), Box<dyn Error>> {
        for (place, route) in self.judge(routes)? {
            self.add(place, route);
        }
        Ok(())
    }

    /// Asks rustc which of these paths another crate can use, and notes what it says. The compiled crate
    /// need not have all that is documented, for example, or two `*` bring one name.
    fn judge(&self, routes: Vec<(Place, Route)>) -> Result<Vec<(Place, Route)>, Box<dyn Error>> {
        // Unstable ways are open too: rustc lets some of what is in an unstable module through. What is in `bool`
        // has a path, even if no module offers the type.
        let is_open = |(place, route): &(Place, Route)| {
            let is_in_named_type = self.crates.block_of(*place).is_some()
                && self.primitives.contains_key(&*route.segments[0]);
            route.refused.is_none() && (!route.listed_only || is_in_named_type)
        };
        let (open, mut judged): (Vec<_>, Vec<_>) = routes.into_iter().partition(is_open);
        let question = |(place, route): &(Place, Route)| {
            Question::path(&route.location(), self.crates.kind(*place))
        };
        let accepted = self
            .rustc
            .settle(open, question, |(place, mut route), refusal| {
                match refusal.cause {
                    Cause::Path(Never::Unstable { feature }) => route.unstable = Some(feature),
                    // Then only rustdoc tells whether this one is unstable.
                    Cause::Several => {}
                    // rustc has found the path and only refuses this use of it, such as of a generic type
                    // without arguments. So the path is free.
                    Cause::Other => route.unstable = None,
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

    fn add(&mut self, place: Place, route: Route) {
        let Found(routes) = self.found.entry(place).or_insert(Found(Vec::new()));
        match routes.binary_search_by(|known| known.rank().cmp(&route.rank())) {
            // Two crates can list one primitive type, which has its own name in both.
            Ok(same) => _ = routes[same].merge(&route),
            Err(position) => routes.insert(position, route),
        }
    }

    /// Adds what is inside the types, variants and traits that `include_container` selects of those found.
    fn add_members(
        &mut self,
        include_container: impl Fn(&ItemEnum) -> bool,
    ) -> Result<(), Box<dyn Error>> {
        let mut members = Vec::new();
        for (&container, found) in &self.found {
            if include_container(&self.crates.item(container).inner) {
                for described in self.crates.every_place(container) {
                    members.extend(self.members_of(described, found.best_route()));
                }
            }
        }
        self.add_judged(members)
    }

    fn members_of(&self, container: Place, route: &Route) -> Vec<(Place, Route)> {
        let crates = self.crates;
        let item = crates.item(container);
        let mut found = Vec::new();
        let mut add = |ids: &[Id], route: &Route| {
            for &id in ids {
                let place = Place { id, ..container };
                let item = crates.item(place);
                if let Some(name) = item.name.as_deref().filter(|_| is_public(item)) {
                    found.push((place, route.clone().step(name).pass(item)));
                }
            }
        };
        let members = members(&item.inner);
        add(&members.own, route);
        let name = item.name.as_deref().unwrap_or_default();
        for &id in members.implementations {
            let block = crates.item(Place { id, ..container });
            // Only a primitive type has `impl` blocks in more than one crate.
            if let ItemEnum::Impl(implementation) = &block.inner
                && implementation.trait_.is_none()
                && crates.should_include_primitive_impl(container.krate, name, block)
            {
                add(&implementation.items, &route.clone().pass(block));
            }
        }
        found
    }
}

impl Found {
    pub fn best_route(&self) -> &Route {
        &self.0[0]
    }

    /// The best way, and all that a script could use as well as that. If no way works, all of them, since each
    /// can have a reason of its own.
    pub fn best_routes(&self) -> impl Iterator<Item = &Route> {
        let best = self.best_route().obstacle();
        let routes = self.0.iter();
        let works = best < Obstacle::Unstable;
        routes.take_while(move |route| !works || route.obstacle() == best)
    }

    pub fn locations(&self) -> impl Iterator<Item = Location> {
        self.best_routes().map(Route::location)
    }
}
