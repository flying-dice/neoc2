//! Finds what a `use` or an `extern crate` leads to.

use rustdoc_types::ItemEnum;

use super::{Crates, Place};

impl Crates {
    /// The name that an item gives in its module. An `impl`, a `*` and `_` give none.
    pub fn name(&self, place: Place) -> Option<&str> {
        let item = self.item(place);
        match &item.inner {
            ItemEnum::Use(reexport) if reexport.is_glob || reexport.name == "_" => None,
            ItemEnum::Use(reexport) => Some(&reexport.name),
            ItemEnum::ExternCrate { name, .. } => Some(name),
            _ => item.name.as_deref(),
        }
    }

    /// What an item stands for, if it is not that itself and a file tells.
    pub fn leads_to(&self, place: Place) -> Option<Place> {
        match &self.item(place).inner {
            ItemEnum::Use(reexport) => match reexport.id {
                Some(id) => self.resolve(place.krate, id),
                // rustdoc gives none for a primitive type.
                None => self.reexported_primitive(place, &reexport.source),
            },
            ItemEnum::ExternCrate { name, rename } => {
                self.imported(place.krate, name, rename.as_deref())
            }
            ItemEnum::Primitive(primitive) => self.primitive(&primitive.name),
            _ => None,
        }
    }

    /// The root of the crate that an `extern crate` offers. `rustdoc-types` says that `name` is that
    /// crate and `rename` its new name, but for `extern crate base as other` rustdoc writes the name
    /// `other` and the rename `base`. For `extern crate self as other` the rename is `self`, which is
    /// `krate` itself.
    fn imported(&self, krate: usize, name: &str, rename: Option<&str>) -> Option<Place> {
        match rename {
            Some("self") => Some(self.root_of(krate)),
            _ => self.named(rename.unwrap_or(name)),
        }
    }

    /// The primitive type that the `use` of this path leads to. The path can go through another `use`
    /// that gives the type a new name, even that of another primitive type.
    fn reexported_primitive(&self, reexport: Place, path: &str) -> Option<Place> {
        let module = *self.parents.get(&reexport)?;
        let (module, name) = match path.rsplit_once("::") {
            None => (module, path),
            // Known without the file of that crate.
            Some((
                "core::primitive" | "std::primitive" | "::core::primitive" | "::std::primitive",
                name,
            )) => return self.primitive(name),
            Some((path, name)) => (self.follow(module, path)?, name),
        };
        let others = self.named_in(module, name);
        let others = others.filter(|&other| other != reexport);
        let mut targets = others.filter_map(|other| self.leads_to(other));
        let renamed =
            targets.find(|&target| matches!(self.item(target).inner, ItemEnum::Primitive(_)));
        // Without a path, it can be the name that the type has everywhere.
        renamed.or_else(|| self.primitive(path))
    }

    /// The module that a path leads to which is written in `module`.
    fn follow(&self, module: Place, path: &str) -> Option<Place> {
        let mut names = path.split("::");
        let start = match names.next()? {
            "" => self.named(names.next()?)?,
            "crate" => self.root_of(module.krate),
            "self" => module,
            "super" => *self.parents.get(&module)?,
            name => self.module_in(module, name).or_else(|| self.named(name))?,
        };
        names.try_fold(start, |module, name| match name {
            "super" => self.parents.get(&module).copied(),
            _ => self.module_in(module, name),
        })
    }

    fn module_in(&self, module: Place, name: &str) -> Option<Place> {
        let items = self.named_in(module, name);
        // A `use` without an id leads to a primitive type, maybe through the path that is followed here.
        let items = items.filter(|&place| {
            !matches!(&self.item(place).inner, ItemEnum::Use(reexport) if reexport.id.is_none())
        });
        let mut targets = items.map(|place| self.leads_to(place).unwrap_or(place));
        targets.find(|&target| matches!(self.item(target).inner, ItemEnum::Module(_)))
    }

    /// The items that give this name in a module. What a `*` brings is not among them.
    fn named_in(&self, module: Place, name: &str) -> impl Iterator<Item = Place> {
        let items = match &self.item(module).inner {
            ItemEnum::Module(contents) => &contents.items[..],
            _ => &[],
        };
        let places = items.iter().map(move |&id| Place { id, ..module });
        places.filter(move |&place| self.name(place) == Some(name))
    }
}
