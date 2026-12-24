//! Joins what rustdoc says about a crate and about the crates that it takes items from.
//!
//! Ids count within one file. What they stand for has a path and a kind, and with these it is
//! found in the file of the crate that defines it.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    error::Error,
    path::Path,
};

use rustdoc_types::{
    Attribute, Crate, Id, Item, ItemEnum, ItemKind, ItemSummary, StabilityLevel, StructKind,
    VariantKind,
};

use crate::{file, plan::in_one_line};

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
    /// The `impl` block or the trait of each item that is in one.
    blocks: HashMap<Place, Place>,
}

impl Crates {
    pub fn read(files: &[impl AsRef<Path>]) -> Result<Self, Box<dyn Error>> {
        let mut crates: Vec<Crate> = Vec::new();
        for file in files {
            let shown = file.as_ref().display();
            let description =
                file::read(file.as_ref()).map_err(|error| format!("{shown}: {error}"))?;
            let name = name_of(&description);
            if crates.iter().any(|other| name_of(other) == name) {
                let error = format!(
                    "{shown}: another file describes a crate `{name}` too, and rustdoc does not tell \
                     which of them an item comes from"
                );
                return Err(error.into());
            }
            crates.push(description);
        }
        if crates.is_empty() {
            return Err("no file with rustdoc's JSON was given".into());
        }
        Ok(Self::join(crates))
    }

    fn join(crates: Vec<Crate>) -> Self {
        let ambiguous = ambiguous_names(&crates);
        let mut by_path = HashMap::new();
        let mut primitives: BTreeMap<String, Vec<Place>> = BTreeMap::new();
        let mut blocks = HashMap::new();
        for (krate, description) in crates.iter().enumerate() {
            blocks.extend(items_in_blocks(krate, description));
            for (&id, item) in &description.index {
                let place = Place { krate, id };
                // Methods of primitive types have a path as if they were functions of a module.
                if item.crate_id != 0 || blocks.contains_key(&place) {
                    continue;
                }
                if let ItemEnum::Primitive(primitive) = &item.inner {
                    let places = primitives.entry(primitive.name.clone()).or_default();
                    places.push(place);
                } else if let Some(summary) = description.paths.get(&id)
                    && !ambiguous.contains(name_of(description))
                {
                    let key = (summary.path.join("::"), summary.kind);
                    let known = by_path.entry(key).or_insert(place);
                    // The index has no order, and the result may not depend on it.
                    *known = place.min(*known);
                }
            }
        }
        Self {
            crates,
            by_path,
            primitives,
            blocks,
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
        name_of(&self.crates[0])
    }

    pub fn item(&self, place: Place) -> &Item {
        let item = self.crates[place.krate].index.get(&place.id);
        item.expect("`file::read` refuses a file that names an item without describing it")
    }

    /// The `impl` block or the trait that an item is in, if it is in one.
    pub fn block_of(&self, place: Place) -> Option<&ItemEnum> {
        let &block = self.blocks.get(&place)?;
        Some(&self.item(block).inner)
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
    fn primitive(&self, name: &str) -> Option<Place> {
        self.primitives.get(name)?.first().copied()
    }

    /// Every primitive type that a file describes, by its name.
    pub fn primitives(&self) -> impl Iterator<Item = (&str, Place)> {
        let primitives = self.primitives.iter();
        primitives.map(|(name, places)| (name.as_str(), places[0]))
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
            // rustdoc gives no id for a primitive type, and does not tell which one it is. rustc does.
            ItemEnum::Use(reexport) => self.resolve(place.krate, reexport.id?),
            // `rustdoc-types` says that `name` is the crate and `rename` its new name, but for
            // `extern crate base as other` rustdoc writes the name `other` and the rename `base`.
            ItemEnum::ExternCrate { rename, .. } if rename.as_deref() == Some("self") => {
                Some(self.root_of(place.krate))
            }
            // If `--extern` has given the crate another name, rustdoc only knows that one. Then this finds none,
            // unless the crate uses another one that is really called so.
            ItemEnum::ExternCrate { name, rename } => {
                let name = rename.as_ref().unwrap_or(name);
                let mut known = self.crates[place.krate].external_crates.values();
                known.find(|known| known.name == *name)?;
                let root = (name.clone(), ItemKind::Module);
                self.by_path.get(&root).copied()
            }
            ItemEnum::Primitive(primitive) => self.primitive(&primitive.name),
            _ => None,
        }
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

    /// Whether to take an `impl` block of a primitive type from the file of `describing_crate`. Each file
    /// repeats the blocks of the crates that it knows. Such a copy only counts if no file of the crate that
    /// has the block describes the type, and only once.
    pub fn should_include_primitive_impl(
        &self,
        describing_crate: usize,
        primitive: &str,
        block: &Item,
    ) -> bool {
        let external_crates = &self.crates[describing_crate].external_crates;
        let Some(other) = external_crates.get(&block.crate_id) else {
            return true; // It is this crate's own.
        };
        let mut places = self.primitives.get(primitive).into_iter().flatten();
        let has_block = |place: &Place| {
            let description = &self.crates[place.krate];
            let mut known = description.external_crates.values();
            name_of(description) == other.name
                || place.krate < describing_crate && known.any(|known| known.name == other.name)
        };
        !places.any(has_block)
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

pub fn name_of(description: &Crate) -> &str {
    let root = description.index.get(&description.root);
    let name = root.and_then(|root| root.name.as_deref());
    name.unwrap_or_default()
}

/// The names that a file has for two crates, as for two versions of one. A file has the version of its own
/// crate only, so nobody can say which of the two another file describes.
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

/// What is in the `impl` blocks and the traits of a crate, each with the one that it is in.
fn items_in_blocks(krate: usize, description: &Crate) -> impl Iterator<Item = (Place, Place)> {
    description.index.iter().flat_map(move |(&block, item)| {
        let ids = match &item.inner {
            ItemEnum::Impl(implementation) => &implementation.items[..],
            ItemEnum::Trait(item) => &item.items,
            _ => &[],
        };
        let block = Place { krate, id: block };
        ids.iter().map(move |&id| (Place { krate, id }, block))
    })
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

/// The conditions that a crate tells with `#[doc(cfg(..))]`.
pub fn cfg_conditions(item: &Item) -> impl Iterator<Item = String> {
    item.attrs.iter().filter_map(|attribute| match attribute {
        Attribute::Other(text) => {
            let condition = text.strip_prefix("#[doc(cfg(")?.strip_suffix("))]")?;
            Some(in_one_line(condition))
        }
        _ => None,
    })
}

/// The feature that an item needs, if it is not in stable Rust. rustc looks at what a path names, and so
/// not at the `use` or the `impl` that brings it.
pub fn unstable_feature(item: &Item) -> Option<&str> {
    if let ItemEnum::Use(_) | ItemEnum::ExternCrate { .. } | ItemEnum::Impl(_) = item.inner {
        return None;
    }
    let stability = item.stability.as_ref()?;
    matches!(stability.level, StabilityLevel::Unstable).then_some(&stability.feature)
}

/// The features of a processor that a function needs.
pub fn processor_features(item: &Item) -> Vec<String> {
    let features = item.attrs.iter().filter_map(|attribute| match attribute {
        Attribute::TargetFeature { enable } => Some(enable),
        _ => None,
    });
    features.flatten().map(|name| in_one_line(name)).collect()
}
