//! Finds every public item of a crate, and the paths that lead to it.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    mem,
};

use rustdoc_types::{Item, ItemEnum, ItemKind, StructKind, VariantKind, Visibility};

use crate::{
    crates::{Crates, Place, conditions, members, unstable_feature},
    plan::{Location, Missing},
};

/// A way to an item.
#[derive(Clone)]
pub struct Route {
    segments: Vec<String>,
    /// rustdoc lists primitive types in the root of a crate, but no path leads there.
    listed_only: bool,
    /// The first unstable feature that is needed on the way.
    pub unstable: Option<String>,
    /// Why nobody can say that this path leads to the item, and to nothing else.
    pub unclear: Option<Missing>,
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
    pub routes: Vec<Route>,
    pub owner: Owner,
}

/// Rust keeps types, values, macros and fields apart: one name can stand for one of each.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Namespace {
    Types,
    Values,
    Macros,
    Fields,
}

/// What a `use` can take if no file tells what it leads to.
const UNKNOWN: &[Namespace] = &[Namespace::Types, Namespace::Values, Namespace::Macros];

type Names = BTreeSet<(String, Namespace)>;

/// A `*`, and what it leads to if a file tells.
struct Glob {
    reexport: Place,
    target: Option<Place>,
}

pub fn public_items(crates: &Crates) -> BTreeMap<Place, Found> {
    let mut search = Search {
        crates,
        found: BTreeMap::new(),
        only_inside: Vec::new(),
        entered: Vec::new(),
        taken_over: Vec::new(),
    };
    let root = crates.root();
    let start = Route {
        segments: Vec::new(),
        listed_only: false,
        unstable: None,
        unclear: None,
        only_on: Vec::new(),
    };
    let item = crates.item(root);
    let name = item.name.as_deref().unwrap_or_default();
    search.add(root, start.step(name, &[item]), Owner::Other);

    search.judge_routes();
    let best = |(&place, found): (&Place, &Found)| (place, found.routes[0].clone());
    let in_modules: Vec<_> = search.found.iter().map(best).collect();
    for (place, route) in in_modules {
        search.add_members(place, &route);
    }
    // Members can share a name, and a variant can be in a module too, by `use`.
    search.judge_routes();
    search.found
}

impl Found {
    fn sort_routes(&mut self) {
        self.routes.sort_by(|a, b| a.rank().cmp(&b.rank()));
        let mut seen = HashSet::new();
        self.routes
            .retain(|route| seen.insert(route.segments.clone()));
    }
}

struct Search<'a> {
    crates: &'a Crates,
    found: BTreeMap<Place, Found>,
    /// Paths with a `*` that only the crate itself can use, as to a `pub(crate)` function. To others,
    /// such a path is an error, even if a second `*` brings a public item under it.
    only_inside: Vec<(Vec<String>, Place)>,
    /// The modules that the current path names. A module can offer one that it is in, and going in
    /// again would only find longer paths to the same.
    entered: Vec<Place>,
    /// The modules that `*` led to since the last name, each with the names that were taken there.
    taken_over: Vec<(Place, Names)>,
}

impl<'a> Search<'a> {
    /// Marks the paths that lead to more than one item, and puts the best route of each item first.
    ///
    /// Two `*` can bring items of one name, and then Rust refuses the name and all that is behind
    /// it. Rust tells a function from a module or a type, but a Luau table does not: the function
    /// gives way, because more than one item can be behind the other.
    fn judge_routes(&mut self) {
        let mut at: HashMap<Vec<String>, BTreeSet<(Namespace, Place)>> = HashMap::new();
        let public = self.found.iter().flat_map(|(&place, found)| {
            let paths = found.routes.iter().map(|route| &route.segments);
            paths.map(move |path| (path, place))
        });
        let only_inside = self.only_inside.iter().map(|(path, place)| (path, *place));
        for (path, place) in public.chain(only_inside) {
            let items = at.entry(path.clone()).or_default();
            items.extend(namespaces(self.crates, place).iter().map(|&n| (n, place)));
        }
        let is_shared = |path: &[String], own: Namespace| {
            let rivals =
                |other| other == own || (own, other) == (Namespace::Values, Namespace::Types);
            let items = at.get(path).into_iter().flatten();
            items.filter(|&&(other, _)| rivals(other)).count() > 1
        };
        for (&place, found) in &mut self.found {
            let own = namespaces(self.crates, place).first();
            for route in &mut found.routes {
                let path = &route.segments;
                if own.is_some_and(|&own| is_shared(path, own))
                    || (1..path.len()).any(|end| is_shared(&path[..end], Namespace::Types))
                {
                    route.unclear = Some(Missing::SharedName);
                }
            }
            found.sort_routes();
        }
    }

    fn add(&mut self, place: Place, route: Route, owner: Owner) {
        if !self.entered.contains(&place) {
            self.entered.push(place);
            let around = mem::take(&mut self.taken_over);
            self.take_over_module(place, &route, Names::new());
            self.taken_over = around;
            self.entered.pop();
        }
        let found = self.found.entry(place).or_insert(Found {
            routes: Vec::new(),
            owner,
        });
        found.routes.push(route);
    }

    fn take_over_module(&mut self, module: Place, route: &Route, taken: Names) {
        let visit = (module, taken);
        if !self.taken_over.contains(&visit) {
            self.taken_over.push(visit.clone());
            let (module, taken) = visit;
            self.add_module(module, route, &taken);
            self.taken_over.pop();
        }
    }

    /// Adds what a module offers, without the names that are `taken`: what a module declares hides
    /// what it takes over with `*`, even if only the crate itself can use it.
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
            if let ItemEnum::Use(reexport) = &item.inner
                && reexport.is_glob
                && is_public(item)
            {
                globs.push(Glob {
                    reexport: place,
                    target: self.crates.reexported(module.krate, reexport),
                });
            }
            let Some((name, target)) = self.named_by(place) else {
                continue;
            };
            let target_item = self.crates.item(target);
            let own = namespaces(self.crates, target);
            let full_names: Vec<_> = own
                .iter()
                .map(|&namespace| (name.to_owned(), namespace))
                .collect();
            // What a `use` leads to can be unknown. Then any of its names may be the only one.
            let decisive = if own == UNKNOWN { own.len() } else { 1 };
            let is_hidden = full_names.iter().take(decisive).any(|n| taken.contains(n));
            if !is_hidden && !is_public(item) && self.is_brought_inside(item, module) {
                self.only_inside
                    .push((route.step(name, &[]).segments, target));
            }
            if !is_hidden && is_public(item) {
                let route = match item.inner {
                    ItemEnum::Primitive(_) => route.listed(name, &[item, target_item]),
                    _ => route.step(name, &[item, target_item]),
                };
                self.add(target, route, Owner::Other);
            }
            declared.extend(full_names);
        }
        self.add_globs(&globs, route, &declared);
    }

    /// Whether the crate itself can use an item of `module`, which is not public, where the current path
    /// leads. A `*` only brings what is visible where it is written.
    fn is_brought_inside(&self, item: &Item, module: Place) -> bool {
        let Some((_, importers)) = self.taken_over.split_last() else {
            return false;
        };
        let module_path = |id| Some(&self.crates.summary(module.krate, id)?.path);
        let sees = |importer: Place| match &item.visibility {
            Visibility::Public | Visibility::Default | Visibility::Crate => true,
            Visibility::Restricted { parent, .. } => module_path(*parent)
                .zip(module_path(importer.id))
                .is_some_and(|(scope, importer)| importer.starts_with(scope)),
        };
        !importers.is_empty()
            && importers
                .iter()
                .all(|&(importer, _)| importer.krate == module.krate && sees(importer))
    }

    /// Adds what the `*` of one module bring, without the names that are `taken`.
    fn add_globs(&mut self, globs: &[Glob], route: &Route, taken: &Names) {
        for glob in globs {
            let mut route = route.clone();
            let mut others = globs.iter().filter(|other| other.reexport != glob.reexport);
            if others.any(|other| self.has_unknown_names(other.target, &mut HashSet::new())) {
                route.unclear = Some(Missing::Description);
            }
            self.add_glob(glob, &route, taken);
        }
    }

    /// The name that an item gives in its module, and what it stands for: the item itself, if no file
    /// tells what that is. An `impl`, a `*` and `_` give no name.
    fn named_by(&self, place: Place) -> Option<(&'a str, Place)> {
        let item = self.crates.item(place);
        let (name, target) = match &item.inner {
            ItemEnum::Use(reexport) if reexport.is_glob || reexport.name == "_" => return None,
            ItemEnum::Use(reexport) => (
                &reexport.name,
                self.crates.reexported(place.krate, reexport),
            ),
            ItemEnum::ExternCrate { name, rename } => (
                name,
                self.crates.imported(place.krate, name, rename.as_deref()),
            ),
            ItemEnum::Primitive(primitive) => {
                (&primitive.name, self.crates.primitive(&primitive.name))
            }
            _ => (item.name.as_ref()?, None),
        };
        Some((name, target.unwrap_or(place)))
    }

    /// Whether a `*` that leads here can bring names that no file tells. If another `*` brings one of
    /// them too, Rust refuses it.
    fn has_unknown_names(&self, target: Option<Place>, seen: &mut HashSet<Place>) -> bool {
        let Some(target) = target else {
            return true;
        };
        let ItemEnum::Module(module) = &self.crates.item(target).inner else {
            return false;
        };
        seen.insert(target)
            && module.items.iter().any(|&id| {
                let item = self.crates.item(Place { id, ..target });
                matches!(&item.inner, ItemEnum::Use(reexport)
                    if reexport.is_glob
                        && is_public(item)
                        && self.has_unknown_names(self.crates.reexported(target.krate, reexport), seen))
            })
    }

    fn add_glob(&mut self, glob: &Glob, route: &Route, taken: &Names) {
        let reexport = self.crates.item(glob.reexport);
        let Some(target) = glob.target else {
            return self.add(glob.reexport, route.step("*", &[reexport]), Owner::Other);
        };
        let mut route = route.clone();
        route.pass(reexport);
        if let ItemEnum::Enum(target_enum) = &self.crates.item(target).inner {
            for &id in &target_enum.variants {
                let variant = Place {
                    krate: target.krate,
                    id,
                };
                let item = self.crates.item(variant);
                let name = item.name.clone().unwrap_or_default();
                if !taken.contains(&(name.clone(), Namespace::Types)) {
                    self.add(variant, route.step(&name, &[item]), Owner::Other);
                }
            }
        } else {
            self.take_over_module(target, &route, taken.clone());
        }
    }

    /// Adds what is inside a type or a trait.
    fn add_members(&mut self, container: Place, route: &Route) {
        let owner = match self.crates.item(container).inner {
            ItemEnum::Trait(_) => Owner::Trait,
            _ => Owner::Other,
        };
        let container_name = self.crates.item(container).name.as_deref();
        let container_name = container_name.unwrap_or_default();
        for described in self.crates.every_place(container) {
            let krate = described.krate;
            let members = members(&self.crates.item(described).inner);
            for member in members.own {
                self.add_member(Place { krate, id: member }, route, &[], owner);
            }
            for &block in members.implementations {
                let block = Place { krate, id: block };
                let item = self.crates.item(block);
                // Only a primitive type has `impl` blocks in more than one crate.
                if let ItemEnum::Impl(implementation) = &item.inner
                    && implementation.trait_.is_none()
                    && self.crates.is_told_by(krate, container_name, item)
                {
                    let owner = Owner::Implementation(block);
                    for &member in &implementation.items {
                        self.add_member(Place { krate, id: member }, route, &[item], owner);
                    }
                }
            }
        }
    }

    fn add_member(&mut self, place: Place, route: &Route, around: &[&Item], owner: Owner) {
        let item = self.crates.item(place);
        if !is_public(item) {
            return;
        }
        let name = item.name.as_deref().unwrap_or_default();
        let mut route = route.step(name, around);
        route.pass(item);
        self.add_members(place, &route);
        self.add(place, route, owner);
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
        self.obstacles() <= other.obstacles()
    }

    /// The key to sort by, so that the way to use comes first: one that works, then the shortest.
    fn rank(&self) -> ([bool; 3], usize, &[String]) {
        (self.obstacles(), self.segments.len(), &self.segments)
    }

    /// What keeps a script from this way, the worst first.
    fn obstacles(&self) -> [bool; 3] {
        let is_unstable = self.unstable.is_some();
        [is_unstable, self.unclear.is_some(), self.listed_only]
    }

    fn step(&self, name: &str, through: &[&Item]) -> Self {
        let mut route = self.clone();
        route.segments.push(name.to_owned());
        for item in through {
            route.pass(item);
        }
        route
    }

    fn listed(&self, name: &str, through: &[&Item]) -> Self {
        Self {
            segments: vec![name.to_owned()],
            listed_only: true,
            ..self.step(name, through)
        }
    }

    fn pass(&mut self, item: &Item) {
        if self.unstable.is_none() {
            self.unstable = unstable_feature(item).map(str::to_owned);
        }
        for condition in conditions(item) {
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

/// The namespaces that an item takes its name in. The first is the one where a path to the item looks.
/// [`UNKNOWN`] if no file tells, and none for a `*`, which has no name.
fn namespaces(crates: &Crates, place: Place) -> &'static [Namespace] {
    use Namespace::{Fields, Macros, Types, Values};
    let kind = match &crates.item(place).inner {
        ItemEnum::Use(reexport) if reexport.is_glob => return &[],
        ItemEnum::Use(reexport) => {
            let summary = reexport.id.and_then(|id| crates.summary(place.krate, id));
            match summary {
                Some(summary) => summary.kind,
                None => return UNKNOWN,
            }
        }
        ItemEnum::Struct(item) if matches!(item.kind, StructKind::Plain { .. }) => return &[Types],
        ItemEnum::Variant(item) if matches!(item.kind, VariantKind::Struct { .. }) => {
            return &[Types];
        }
        item => item.item_kind(),
    };
    match kind {
        ItemKind::Function | ItemKind::Constant | ItemKind::AssocConst | ItemKind::Static => {
            &[Values]
        }
        ItemKind::Macro | ItemKind::ProcAttribute | ItemKind::ProcDerive => &[Macros],
        ItemKind::StructField => &[Fields],
        // A value too, unless it has named fields.
        ItemKind::Struct | ItemKind::Variant => &[Types, Values],
        ItemKind::Module
        | ItemKind::ExternCrate
        | ItemKind::Use
        | ItemKind::Union
        | ItemKind::Enum
        | ItemKind::TypeAlias
        | ItemKind::Trait
        | ItemKind::TraitAlias
        | ItemKind::Impl
        | ItemKind::ExternType
        | ItemKind::AssocType
        | ItemKind::Primitive
        | ItemKind::Keyword
        | ItemKind::Attribute => &[Types],
    }
}
