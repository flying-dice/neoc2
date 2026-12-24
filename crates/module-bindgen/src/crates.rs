//! Reads rustdoc's JSON of a crate and of the crates it takes items from, and joins them.
//!
//! Ids count within one file. What they stand for has a path and a kind, and with these it is
//! found in the file of the crate that defines it.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    error::Error,
    fs,
    path::Path,
};

use rustdoc_types::{
    Attribute, Crate, FORMAT_VERSION, Id, Item, ItemEnum, ItemKind, ItemSummary, StabilityLevel,
    StructKind, VariantKind,
};
use serde::de::DeserializeOwned;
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
    /// Without the items of a crate whose name is ambiguous.
    by_path: HashMap<(String, ItemKind), Place>,
    /// Several crates can add methods to a primitive type: `f64` has some from core and some from
    /// std.
    primitives: BTreeMap<String, Vec<Place>>,
}

impl Crates {
    pub fn read(files: &[impl AsRef<Path>]) -> Result<Self, Box<dyn Error>> {
        let mut crates: Vec<Crate> = Vec::new();
        for file in files {
            let file = file.as_ref();
            let description = read(file).map_err(|error| format!("{}: {error}", file.display()))?;
            let name = name_of(&description);
            if crates.iter().any(|other| name_of(other) == name) {
                return Err(format!(
                    "{}: another file describes a crate `{name}` too, and rustdoc does not tell \
                     which of them an item comes from",
                    file.display()
                )
                .into());
            }
            crates.push(description);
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
            let in_implementations = in_implementations(description);
            for (&id, item) in &description.index {
                // Methods of primitive types have a path as if they were functions of a module.
                if item.crate_id != 0 || in_implementations.contains(&id) {
                    continue;
                }
                let place = Place { krate, id };
                if let ItemEnum::Primitive(primitive) = &item.inner {
                    let places = primitives.entry(primitive.name.clone()).or_default();
                    places.push(place);
                } else if let Some(summary) = description.paths.get(&id)
                    && !ambiguous.contains(name_of(description))
                {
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

    /// The name of the first crate.
    pub fn name(&self) -> &str {
        self.crate_name(0)
    }

    fn crate_name(&self, krate: usize) -> &str {
        name_of(&self.crates[krate])
    }

    pub fn item(&self, place: Place) -> &Item {
        let item = self.crates[place.krate].index.get(&place.id);
        item.expect("`read` refuses a file that names an item without describing it")
    }

    /// The path and kind of what has this id in the file of `krate`.
    pub fn summary(&self, krate: usize, id: Id) -> Option<&ItemSummary> {
        self.crates[krate].paths.get(&id)
    }

    /// Where the item is described that has this id in the file of `krate`. `None` if the file of
    /// its crate was not given, if nobody can say so, or if rustdoc leaves the item out.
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

    /// The first place of a primitive type, which stands for all of them.
    pub fn primitive(&self, name: &str) -> Option<Place> {
        self.primitives.get(name)?.first().copied()
    }

    /// The name that an item gives in its module. An `impl` and `_` give none.
    pub fn name_in_module(&self, place: Place) -> Option<&str> {
        let item = self.item(place);
        let name = match &item.inner {
            ItemEnum::Use(reexport) => Some(&reexport.name),
            ItemEnum::ExternCrate { name, .. } => Some(name),
            _ => item.name.as_ref(),
        };
        name.map(String::as_str).filter(|&name| name != "_")
    }

    /// What an item stands for, if it is not that itself and a file tells.
    pub fn leads_to(&self, place: Place) -> Option<Place> {
        match &self.item(place).inner {
            ItemEnum::Use(reexport) => match reexport.id {
                Some(id) => self.resolve(place.krate, id),
                // rustdoc gives none for a primitive type. If another `use` has given the type a new
                // name, this finds none or the wrong one, which rustc then refuses.
                None => self.primitive(last_segment(&reexport.source)),
            },
            // `rustdoc-types` says that `name` is the crate and `rename` its new name, but for
            // `extern crate base as other` rustdoc writes the name `other` and the rename `base`.
            ItemEnum::ExternCrate { rename, .. } if rename.as_deref() == Some("self") => {
                Some(self.root_of(place.krate))
            }
            ItemEnum::ExternCrate { name, rename } => {
                let root = (rename.as_ref().unwrap_or(name).clone(), ItemKind::Module);
                self.by_path.get(&root).copied()
            }
            ItemEnum::Primitive(primitive) => self.primitive(&primitive.name),
            _ => None,
        }
    }

    /// Every condition that a file has for an item.
    pub fn conditions(&self) -> BTreeSet<&str> {
        let items = self.crates.iter().flat_map(|krate| krate.index.values());
        items.flat_map(cfg_conditions).collect()
    }

    /// The kind of an item. For a `use`, it is the kind of what it names, which rustdoc does not always
    /// tell.
    pub fn kind(&self, place: Place) -> Option<ItemKind> {
        match &self.item(place).inner {
            ItemEnum::Use(reexport) => match reexport.id {
                Some(id) => Some(self.summary(place.krate, id)?.kind),
                None => Some(ItemKind::Primitive),
            },
            item => Some(item.item_kind()),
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
        let places = match &self.item(place).inner {
            ItemEnum::Primitive(primitive) => self.primitives.get(&primitive.name),
            _ => None,
        };
        places.cloned().unwrap_or_else(|| vec![place])
    }
}

fn name_of(description: &Crate) -> &str {
    let root = description.index.get(&description.root);
    root.and_then(|root| root.name.as_deref())
        .unwrap_or_default()
}

/// The names that a file has for two crates, as for two versions of one. No file says which of them it
/// describes.
fn ambiguous_names(crates: &[Crate]) -> HashSet<&str> {
    let mut ambiguous = HashSet::new();
    for description in crates {
        let others = description.external_crates.values();
        // std brings crates that only it can use, in the folder where core is too.
        let core = others.clone().find(|other| other.name == "core");
        let toolchain = core.and_then(|core| core.path.parent());
        let usable = others.filter(|other| toolchain.is_none() || other.path.parent() != toolchain);
        let names = usable.map(|other| other.name.as_str());
        let mut seen = HashSet::from([name_of(description)]);
        ambiguous.extend(names.filter(|&name| !seen.insert(name)));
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
pub fn cfg_conditions(item: &Item) -> impl Iterator<Item = &str> {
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

fn read(file: &Path) -> Result<Crate, Box<dyn Error>> {
    let text = fs::read_to_string(file)?;
    let description: Result<Crate, _> = parse(&text);
    // JSON of another version may not even parse, so the version is the better thing to report.
    let version = match &description {
        Ok(description) => description.format_version.into(),
        Err(_) => parse::<Value>(&text)?["format_version"].clone(),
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

/// Like `serde_json::from_str`, which gives up where types are nested more than 20 deep.
pub fn parse<T: DeserializeOwned>(text: &str) -> serde_json::Result<T> {
    let mut json = serde_json::Deserializer::from_str(text);
    json.disable_recursion_limit();
    let value = T::deserialize(serde_stacker::Deserializer::new(&mut json))?;
    json.end()?;
    Ok(value)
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
