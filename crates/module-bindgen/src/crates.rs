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
    Use,
};
use serde::Serialize;
use serde_json::Value;

/// The crate that defines an item, by its position in [`Crates`], and the item's id there.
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
            // Methods of primitive types are listed as if they were functions of a module.
            let methods: HashSet<Id> = description
                .index
                .values()
                .filter_map(|item| match &item.inner {
                    ItemEnum::Impl(implementation) => Some(&implementation.items),
                    _ => None,
                })
                .flatten()
                .copied()
                .collect();
            for (&id, item) in &description.index {
                if item.crate_id != 0 || methods.contains(&id) {
                    continue;
                }
                let place = Place { krate, id };
                if let ItemEnum::Primitive(primitive) = &item.inner {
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
        let index = &self.crates[place.krate].index;
        // Going on would leave something out in silence.
        index
            .get(&place.id)
            .expect("rustdoc's JSON names an item that it does not have")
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
            None => self.primitive(&reexport.name),
        }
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

    /// Whether an item in the file of `krate`, inside a primitive type, is to be read there. Each file
    /// repeats what other crates add to the type. That is only needed if the other crate's own file
    /// is not given, or does not have the type: then what it adds is missing there.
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
        let others = others
            .filter(|other| toolchain.is_none() || other.path.parent() != toolchain)
            .map(|other| other.name.as_str());
        others.chain([name_of(description)]).collect()
    });
    let mut ambiguous = HashSet::new();
    for names in known.chain([given]) {
        let mut seen = HashSet::new();
        let twice = names.into_iter().filter(|&name| !seen.insert(name));
        ambiguous.extend(twice.map(str::to_owned));
    }
    ambiguous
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
    Ok(description?)
}
