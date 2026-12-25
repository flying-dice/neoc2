use std::{collections::BTreeSet, path::Path};

use toml_edit::{DocumentMut, Item, Table, Value};

use crate::{
    Error,
    names::{self, Dependencies},
    release::Release,
};

pub const FILE: &str = "neoc.toml";

/// The `neoc.toml` of a project or a package. Changing it keeps its comments and its order.
pub struct Manifest {
    document: DocumentMut,
    pub dependencies: Dependencies,
    /// The systems that the package has a native module for.
    pub systems: BTreeSet<String>,
}

impl Manifest {
    /// `origin` is for errors. An empty text is a manifest without anything.
    pub fn parse(text: &str, origin: &Path) -> Result<Self, Error> {
        let in_origin = |error: Error| format!("{}: {error}", origin.display());
        let document: DocumentMut = text
            .parse()
            .map_err(|error| in_origin(format!("{error}")))?;
        let dependencies = parse_dependencies(document.get("dependencies")).map_err(in_origin)?;
        let systems = parse_systems(document.get("native")).map_err(in_origin)?;
        Ok(Self {
            document,
            dependencies,
            systems,
        })
    }

    pub fn set_dependency(&mut self, name: &str, release: &Release) {
        let table = self
            .document
            .entry("dependencies")
            .or_insert(Item::Table(Table::new()));
        let mut text = Value::from(release.to_string());
        if let Some(old) = table.get(name).and_then(Item::as_value) {
            // The comment behind it.
            *text.decor_mut() = old.decor().clone();
        }
        table[name] = Item::Value(text);
        self.dependencies.insert(name.to_owned(), release.clone());
    }

    pub fn text(&self) -> String {
        self.document.to_string()
    }
}

/// Reads a table such as `pears = "example/pears@v1.2.0"`, which the lock file has too.
pub fn parse_dependencies(item: Option<&Item>) -> Result<Dependencies, Error> {
    let Some(item) = item else {
        return Ok(Dependencies::new());
    };
    let table = item
        .as_table_like()
        .ok_or("`dependencies` is not a table")?;
    let mut dependencies = Dependencies::new();
    for (name, release) in table.iter() {
        names::check(name)?;
        if dependencies
            .keys()
            .any(|other: &String| other.eq_ignore_ascii_case(name))
        {
            return Err(format!(
                "`{name}` is there twice, because Luau does not tell upper from lower case"
            ));
        }
        let release = release
            .as_str()
            .ok_or_else(|| format!("`{name}` is not a text such as \"example/{name}@v1.2.0\""))?;
        dependencies.insert(name.to_owned(), release.parse()?);
    }
    Ok(dependencies)
}

fn parse_systems(native: Option<&Item>) -> Result<BTreeSet<String>, Error> {
    let Some(native) = native else {
        return Ok(BTreeSet::new());
    };
    let systems = native.get("systems").and_then(Item::as_array);
    let systems = systems.and_then(|systems| {
        systems
            .iter()
            .map(|system| system.as_str().map(str::to_owned))
            .collect()
    });
    systems
        .filter(|systems: &BTreeSet<_>| !systems.is_empty())
        .ok_or_else(|| {
            "`native` needs `systems`, such as [\"x86_64-unknown-linux-gnu\"]".to_owned()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Manifest, Error> {
        Manifest::parse(text, Path::new(FILE))
    }

    #[test]
    fn a_change_keeps_everything_else() {
        let mut manifest =
            parse("# Mine\n[dependencies]\nplums = \"a/plums@v1.0.0\" # old\n").unwrap();
        manifest.set_dependency("pears", &"a/pears@v2.0.0".parse().unwrap());
        manifest.set_dependency("plums", &"a/plums@v1.1.0".parse().unwrap());
        assert_eq!(
            manifest.text(),
            "# Mine\n[dependencies]\nplums = \"a/plums@v1.1.0\" # old\npears = \"a/pears@v2.0.0\"\n"
        );
    }

    #[test]
    fn a_mistake_is_named() {
        let error = |text| parse(text).err().unwrap();
        assert!(
            error("[dependencies]\nstd = \"a/b@v1.0.0\"").contains("neoc has an `@std` itself")
        );
        assert!(error("[dependencies]\npears = \"a/pears\"").contains("has no version"));
        assert!(error("[dependencies]\npears = 1").contains("is not a text"));
        assert!(error("dependencies = 1").contains("is not a table"));
        assert!(error("[dependencies]\na = \"a/b@v1.0.0\"\nA = \"a/b@v2.0.0\"").contains("twice"));
        assert!(error("[native]").contains("needs `systems`"));
        assert!(error("[dependencies").starts_with("neoc.toml: "));
    }
}
