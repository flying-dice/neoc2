//! Reads rustdoc's JSON of a crate and of the crates it takes items from, and joins them.
//!
//! Ids count within one file. What they stand for has a path and a kind, and with these it is
//! found in the file of the crate that defines it.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    error::Error,
    fs,
    path::Path,
};

use rustdoc_types::{
    Attribute, Crate, FORMAT_VERSION, Id, Item, ItemEnum, ItemKind, ItemSummary, StabilityLevel,
    StructKind, Use, VariantKind,
};
use serde::Serialize;
use serde_json::Value;

/// Where an item is described: the crate whose file has it, by its position in [`Crates`], and the
/// item's id in that file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub krate: usize,
    pub id: Id,
}

pub struct Crates {
    /// The first is the one to make a module of.
    crates: Vec<Crate>,
    by_path: HashMap<(String, ItemKind), Place>,
    /// The names that more than one crate has, such as two versions of one. The JSON of a crate that
    /// uses them tells them apart, but no file says which of them it is itself.
    ambiguous: HashSet<String>,
    /// Several crates can add methods to a primitive type: `f64` has some from core and some from
    /// std.
    primitives: BTreeMap<String, Vec<Place>>,
}

impl Crates {
    pub fn read(files: &[impl AsRef<Path>]) -> Result<Self, Box<dyn Error>> {
        let mut crates = Vec::new();
        for file in files {
            let file = file.as_ref();
            crates.push(read(file).map_err(|error| format!("{}: {error}", file.display()))?);
        }
        if crates.is_empty() {
            return Err("no file with rustdoc's JSON was given".into());
        }
        Ok(Self::join(crates))
    }

    fn join(mut crates: Vec<Crate>) -> Self {
        // So that the order in which they were given does not matter.
        crates[1..].sort_by(|a, b| name_of(a).cmp(name_of(b)));
        let ambiguous = ambiguous_names(&crates);
        let mut by_path = HashMap::new();
        let mut primitives: BTreeMap<String, Vec<Place>> = BTreeMap::new();
        for (krate, description) in crates.iter().enumerate() {
            let is_ambiguous = ambiguous.contains(name_of(description));
            let in_implementations = in_implementations(description);
            for (&id, item) in &description.index {
                // Methods of primitive types have a path as if they were functions of a module.
                if item.crate_id != 0 || in_implementations.contains(&id) {
                    continue;
                }
                let place = Place { krate, id };
                if let ItemEnum::Primitive(primitive) = &item.inner {
                    // Of the first crate, everybody knows which one is meant.
                    if is_ambiguous && krate != 0 {
                        continue;
                    }
                    let places = primitives.entry(primitive.name.clone()).or_default();
                    places.push(place);
                } else if !is_ambiguous && let Some(summary) = description.paths.get(&id) {
                    let known = by_path
                        .entry((summary.path.join("::"), summary.kind))
                        .or_insert(place);
                    // The index has no order, and the result may not depend on it.
                    *known = place.min(*known);
                }
            }
        }
        for places in primitives.values_mut() {
            places.sort();
        }
        Self {
            crates,
            by_path,
            ambiguous,
            primitives,
        }
    }

    pub fn root(&self) -> Place {
        self.root_of(0)
    }

    fn root_of(&self, krate: usize) -> Place {
        let id = self.crates[krate].root;
        Place { krate, id }
    }

    pub fn item(&self, place: Place) -> &Item {
        let item = self.crates[place.krate].index.get(&place.id);
        item.expect("`read` refuses a file that names an item without describing it")
    }

    /// Everything that the JSON of the first crate says about that crate itself.
    pub fn described(&self) -> impl Iterator<Item = (Place, &Item)> {
        let own = self.crates[0]
            .index
            .iter()
            .filter(|(_, item)| item.crate_id == 0);
        own.map(|(&id, item)| (Place { krate: 0, id }, item))
    }

    /// The path and kind of what has this id in the file of `krate`.
    pub fn summary(&self, krate: usize, id: Id) -> Option<&ItemSummary> {
        self.crates[krate].paths.get(&id)
    }

    /// Where the item is described that has this id in the file of `krate`. `None` if the file of
    /// its crate was not given, or if rustdoc leaves the item out.
    pub fn resolve(&self, krate: usize, id: Id) -> Option<Place> {
        let place = Place { krate, id };
        let own = self.crates[krate].index.get(&id);
        if own.is_some_and(|item| item.crate_id == 0) {
            return Some(place);
        }
        let summary = self.summary(krate, id)?;
        if summary.kind == ItemKind::Primitive {
            return self.primitive(summary.path.last()?);
        }
        let key = (summary.path.join("::"), summary.kind);
        self.by_path.get(&key).copied()
    }

    /// What a `use` in this crate leads to. rustdoc gives no id for a primitive type.
    pub fn reexported(&self, krate: usize, reexport: &Use) -> Option<Place> {
        match reexport.id {
            Some(id) => self.resolve(krate, id),
            None => self.reexported_primitive(&reexport.source),
        }
    }

    /// The primitive type that a `use` of this path leads to. The path can go through another `use`
    /// that gives the type a new name, even that of another primitive type.
    fn reexported_primitive(&self, path: &str) -> Option<Place> {
        let (module, name) = match path.rsplit_once("::") {
            None => return self.primitive(path),
            Some(("core::primitive" | "std::primitive", name)) => return self.primitive(name),
            Some(path) => path,
        };
        let key = (module.to_owned(), ItemKind::Module);
        let module = *self.by_path.get(&key)?;
        let ItemEnum::Module(contents) = &self.item(module).inner else {
            return None;
        };
        let mut items = contents.items.iter();
        items.find_map(|&id| match &self.item(Place { id, ..module }).inner {
            ItemEnum::Use(reexport) if reexport.name == name && reexport.id.is_none() => {
                self.reexported_primitive(&reexport.source)
            }
            _ => None,
        })
    }

    /// The first place of a primitive type, which stands for all of them.
    pub fn primitive(&self, name: &str) -> Option<Place> {
        self.primitives.get(name)?.first().copied()
    }

    fn crate_name(&self, krate: usize) -> &str {
        name_of(&self.crates[krate])
    }

    /// The root of the crate with this name, if its file was given and is the only one.
    fn named(&self, name: &str) -> Option<Place> {
        let mut named = (0..self.crates.len()).filter(|&krate| self.crate_name(krate) == name);
        let krate = named.next().filter(|_| !self.ambiguous.contains(name))?;
        Some(self.root_of(krate))
    }

    /// The root of the crate that an `extern crate` offers. `rustdoc-types` says that `name` is that
    /// crate and `rename` its new name, but for `extern crate base as other` rustdoc writes the name
    /// `other` and the rename `base`. For `extern crate self as other` the rename is `self`, which is
    /// `krate` itself.
    pub fn imported(&self, krate: usize, name: &str, rename: Option<&str>) -> Option<Place> {
        match rename {
            Some("self") => Some(self.root_of(krate)),
            _ => self.named(rename.unwrap_or(name)),
        }
    }

    /// Whether to take a method of a primitive type from the file of `krate`. Each file repeats the
    /// methods that other crates add to the type. Such a copy only counts if no file of the crate that
    /// adds the method describes the type.
    pub fn is_told_by(&self, krate: usize, primitive: &str, item: &Item) -> bool {
        let Some(other) = self.crates[krate].external_crates.get(&item.crate_id) else {
            return true; // It is this crate's own.
        };
        let places = self.primitives.get(primitive).into_iter().flatten();
        let mut names = places.map(|place| self.crate_name(place.krate));
        !names.any(|name| name == other.name)
    }

    /// Every place that describes the same item as this one.
    pub fn every_place(&self, place: Place) -> Vec<Place> {
        match &self.item(place).inner {
            // `join` has listed every primitive type that a path leads to.
            ItemEnum::Primitive(primitive) => self.primitives[&primitive.name].clone(),
            _ => vec![place],
        }
    }
}

fn name_of(description: &Crate) -> &str {
    let root = description.index.get(&description.root);
    root.and_then(|root| root.name.as_deref())
        .unwrap_or_default()
}

/// The names that two of the given files have, or that a file has for two crates that it knows.
fn ambiguous_names(crates: &[Crate]) -> HashSet<String> {
    let given: Vec<&str> = crates.iter().map(name_of).collect();
    let known = crates.iter().map(|description| {
        let others = description.external_crates.values();
        // `std` brings crates that only it can use, in the folder where `core` is too.
        let core = others.clone().find(|other| other.name == "core");
        let toolchain = core.and_then(|core| core.path.parent());
        let usable = others.filter(|other| toolchain.is_none() || other.path.parent() != toolchain);
        let names = usable.map(|other| other.name.as_str());
        names.chain([name_of(description)]).collect()
    });
    let mut ambiguous = HashSet::new();
    for names in known.chain([given]) {
        let mut seen = HashSet::new();
        let twice = names.into_iter().filter(|&name| !seen.insert(name));
        ambiguous.extend(twice.map(str::to_owned));
    }
    ambiguous
}

/// What is in the `impl` blocks of a crate.
fn in_implementations(description: &Crate) -> HashSet<Id> {
    let items = description.index.values();
    let implementations = items.filter_map(|item| match &item.inner {
        ItemEnum::Impl(implementation) => Some(&implementation.items),
        _ => None,
    });
    implementations.flatten().copied().collect()
}

/// The name at the end of a path.
pub fn last_segment(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// The parts of a type or a trait.
pub struct Members<'a> {
    /// Its fields, variants or items.
    pub own: Vec<Id>,
    /// Its `impl` blocks.
    pub implementations: &'a [Id],
}

pub fn members(item: &ItemEnum) -> Members<'_> {
    let (own, implementations): (_, &[Id]) = match item {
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
    };
    Members {
        own,
        implementations,
    }
}

/// The conditions of `#[doc(cfg(..))]`, all of which must hold for an item to exist.
pub fn conditions(item: &Item) -> impl Iterator<Item = &str> {
    item.attrs.iter().filter_map(|attribute| match attribute {
        Attribute::Other(text) => text.strip_prefix("#[doc(cfg(")?.strip_suffix("))]"),
        _ => None,
    })
}

/// The feature that an item needs, if it is not in stable Rust.
pub fn unstable_feature(item: &Item) -> Option<&str> {
    let stability = item.stability.as_ref()?;
    matches!(stability.level, StabilityLevel::Unstable).then_some(&stability.feature)
}

/// The features of a processor that a function needs.
pub fn processor_features(item: &Item) -> Option<Vec<String>> {
    item.attrs.iter().find_map(|attribute| match attribute {
        Attribute::TargetFeature { enable } => Some(enable.clone()),
        _ => None,
    })
}

/// A part of a description as JSON again, to search it at any depth.
pub fn json(part: &impl Serialize) -> Value {
    serde_json::to_value(part).expect("it was JSON before")
}

fn read(file: &Path) -> Result<Crate, Box<dyn Error>> {
    let text = fs::read_to_string(file)?;
    let description: Result<Crate, _> = serde_json::from_str(&text);
    // JSON of another version may not even parse, so the version is the better thing to report.
    let version = match &description {
        Ok(description) => description.format_version.into(),
        Err(_) => serde_json::from_str::<Value>(&text)?["format_version"].clone(),
    };
    if version != FORMAT_VERSION {
        return Err(format!("format version {FORMAT_VERSION} expected, got {version}").into());
    }
    let description = description?;
    if !describes_all_it_names(&description) {
        return Err("it names an item that it does not describe".into());
    }
    Ok(description)
}

/// Whether the parts of every item are there. [`Crates::item`] relies on it.
fn describes_all_it_names(description: &Crate) -> bool {
    let is_there = |id: &Id| description.index.contains_key(id);
    let mut items = description.index.values();
    is_there(&description.root)
        && items.all(|item| match &item.inner {
            ItemEnum::Module(module) => module.items.iter().all(is_there),
            ItemEnum::Impl(implementation) => implementation.items.iter().all(is_there),
            other => {
                let members = members(other);
                let mut parts = members.own.iter().chain(members.implementations);
                parts.all(is_there)
            }
        })
}
