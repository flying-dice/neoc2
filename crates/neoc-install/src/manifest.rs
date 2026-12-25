use std::{collections::BTreeSet, path::Path};

use crate::{
    Error,
    luau_data::{self, Table, Value},
    names::{self, Dependencies},
    release::{Release, Repository},
};

/// The manifest of Lute's package manager, Loom, and of the old neoc.
pub const FILE: &str = "loom.config.luau";
const GITHUB: &str = "https://github.com/";

/// The `loom.config.luau` of a project or a package. Changing it keeps its comments and its order.
pub struct Manifest {
    text: String,
    /// What the package calls itself.
    pub name: Option<String>,
    pub dependencies: Dependencies,
    /// The systems that the package has a native module for.
    pub systems: BTreeSet<String>,
}

impl Manifest {
    /// For a project or a package without one. `folder` can become its name.
    pub fn new(folder: &str) -> Self {
        let name = if names::is_valid(folder) {
            folder
        } else {
            "app"
        };
        let text = format!(
            "return {{\n\tpackage = {{\n\t\tname = \"{name}\",\n\t\tversion = \"0.1.0\",\n\t\tdependencies = {{}},\n\t}},\n}}\n"
        );
        Self {
            text,
            name: Some(name.to_owned()),
            dependencies: Dependencies::new(),
            systems: BTreeSet::new(),
        }
    }

    /// `origin` is for errors.
    pub fn parse(text: &str, origin: &Path) -> Result<Self, Error> {
        Self::read(text).map_err(|error| format!("{}: {error}", origin.display()))
    }

    fn read(text: &str) -> Result<Self, Error> {
        let file = luau_data::parse(text)?;
        let package = package_in(&file)?;
        let dependencies = package.get("dependencies").map(parse_dependencies);
        Ok(Self {
            text: text.to_owned(),
            name: package.get("name").and_then(Value::text).map(str::to_owned),
            dependencies: dependencies.transpose()?.unwrap_or_default(),
            systems: file
                .get("native")
                .map(parse_systems)
                .transpose()?
                .unwrap_or_default(),
        })
    }

    pub fn set_dependency(&mut self, name: &str, release: &Release) -> Result<(), Error> {
        let file = luau_data::parse(&self.text)?;
        let package = package_in(&file)?;
        let Some(dependencies) = package.get("dependencies") else {
            self.text = luau_data::insert(&self.text, package, "dependencies = {}");
            return self.set_dependency(name, release);
        };
        let table = table_of(dependencies, "dependencies")?;
        let known = table.get(name).and_then(Value::table);
        self.text = match known.and_then(|dependency| dependency.get("rev")) {
            Some(version) => luau_data::replace(
                &self.text,
                &version.place,
                &format!("\"{}\"", release.tag()),
            ),
            None => {
                let entry = format!(
                    "{} = {{ rev = \"{}\", source = \"{GITHUB}{}\", sourceKind = \"github\" }}",
                    luau_data::key(name),
                    release.tag(),
                    release.repository
                );
                luau_data::insert(&self.text, table, &entry)
            }
        };
        self.dependencies.insert(name.to_owned(), release.clone());
        Ok(())
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

fn package_in(file: &Table) -> Result<&Table, Error> {
    let package = file.get("package").ok_or("it has no `package`")?;
    table_of(package, "package")
}

fn table_of<'a>(value: &'a Value, name: &str) -> Result<&'a Table, Error> {
    let table = value.table();
    table.ok_or_else(|| format!("`{name}` is not a table"))
}

fn parse_dependencies(value: &Value) -> Result<Dependencies, Error> {
    let mut dependencies = Dependencies::new();
    for luau_data::Field {
        name,
        value: dependency,
        ..
    } in &table_of(value, "dependencies")?.fields
    {
        let release = parse_release(table_of(dependency, name)?);
        let release = release.map_err(|error| format!("`{name}`: {error}"))?;
        names::add(&mut dependencies, name, release)?;
    }
    Ok(dependencies)
}

fn parse_release(dependency: &Table) -> Result<Release, Error> {
    let text = |key| {
        let value = dependency.get(key).and_then(Value::text);
        value.ok_or_else(|| format!("it needs a text `{key}`"))
    };
    let kind = text("sourceKind")?;
    if kind != "github" {
        return Err(format!(
            "neoc knows packages only from \"github\", not \"{kind}\""
        ));
    }
    Ok(Release {
        repository: parse_source(text("source")?)?,
        version: crate::release::parse_version(text("rev")?)?,
    })
}

/// As people copy it from a browser or for `git clone`: with or without `.git` or a `/` at the end.
fn parse_source(source: &str) -> Result<Repository, Error> {
    let start = source.get(..GITHUB.len());
    if !start.is_some_and(|start| start.eq_ignore_ascii_case(GITHUB)) {
        return Err(format!(
            "`{source}` is not the address of a repository, such as `{GITHUB}example/pears`"
        ));
    }
    let repository = source[GITHUB.len()..].trim_end_matches('/');
    repository
        .strip_suffix(".git")
        .unwrap_or(repository)
        .parse()
}

fn parse_systems(native: &Value) -> Result<BTreeSet<String>, Error> {
    let systems = table_of(native, "native")?.get("systems");
    let systems = systems.and_then(Value::table).and_then(|systems| {
        let systems = systems.items.iter();
        systems
            .map(|system| system.text().map(str::to_owned))
            .collect()
    });
    systems
        .filter(|systems: &BTreeSet<_>| !systems.is_empty())
        .ok_or_else(|| {
            "`native` needs `systems`, such as { \"x86_64-unknown-linux-gnu\" }".to_owned()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Manifest, Error> {
        Manifest::parse(text, Path::new(FILE))
    }

    const PLUMS: &str = r#"-- Mine
return {
	package = {
		name = "shop",
		version = "1.0.0",
		dependencies = {
			plums = { rev = "v1.0.0", source = "https://github.com/a/plums.git/", sourceKind = "github" }, -- old
		},
	},
}
"#;

    #[test]
    fn a_change_keeps_everything_else() {
        let mut manifest = parse(PLUMS).unwrap();
        for (name, release) in [("my-pears", "a/pears@v2.0.0"), ("plums", "a/plums@v1.1.0")] {
            let release = release.parse().unwrap();
            manifest.set_dependency(name, &release).unwrap();
        }
        let expected = PLUMS.replace("v1.0.0", "v1.1.0").replace(
            "-- old\n",
            "-- old\n\t\t\t[\"my-pears\"] = { rev = \"v2.0.0\", source = \"https://github.com/a/pears\", sourceKind = \"github\" },\n",
        );
        assert_eq!(manifest.text(), expected);
        assert_eq!(
            parse(&expected).unwrap().dependencies,
            manifest.dependencies
        );
    }

    #[test]
    fn a_manifest_without_dependencies_gets_them() {
        for mut manifest in [
            Manifest::new("shop"),
            parse("return { package = { name = \"shop\" } }").unwrap(),
        ] {
            let release: Release = "a/pears@v2.0.0".parse().unwrap();
            manifest.set_dependency("pears", &release).unwrap();
            let read = parse(manifest.text()).unwrap();
            assert_eq!(read.name.as_deref(), Some("shop"));
            assert_eq!(read.dependencies["pears"], release);
        }
    }

    #[test]
    fn a_mistake_is_named() {
        let error = |text: &str| parse(text).err().unwrap();
        let in_dependencies = |dependencies: &str| {
            error(&format!(
                "return {{ package = {{ dependencies = {dependencies} }} }}"
            ))
        };
        assert!(in_dependencies("1").contains("`dependencies` is not a table"));
        assert!(in_dependencies("{ pears = 1 }").contains("`pears` is not a table"));
        assert!(in_dependencies("{ pears = {} }").contains("`pears`: it needs a text"));
        assert!(error(&PLUMS.replace("\"github\"", "\"path\"")).contains("not \"path\""));
        assert!(error(&PLUMS.replace("github.com", "gitlab.com")).contains("not the address"));
        assert!(error(&PLUMS.replace("v1.0.0", "main")).contains("`main` is not a version"));
        assert!(error("return {}").starts_with("loom.config.luau: it has no `package`"));
        assert!(error("return { package = {}, native = {} }").contains("needs `systems`"));
    }
}
