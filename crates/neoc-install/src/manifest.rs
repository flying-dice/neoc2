use std::{collections::BTreeSet, path::Path};

use crate::{
    Error,
    github::GITHUB,
    luau_data::{self, Table, Value},
    names::{self, Dependencies},
    release::{Release, Repository},
};

/// The manifest of Lute's package manager, Loom, and of the old neoc.
pub const FILE: &str = "loom.config.luau";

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
    /// For a project or a package without one. It is called `app` if no package can have the wanted name.
    pub fn new(wanted_name: &str) -> Self {
        let name = if names::is_valid(wanted_name) {
            wanted_name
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
        let name = package.get("name").map(|name| {
            let name = name.text();
            name.ok_or("the `name` of its `package` is not a text")
        });
        Ok(Self {
            text: text.to_owned(),
            name: name.transpose()?.map(str::to_owned),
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
        let quoted_tag = format!("\"{}\"", release.tag());
        let entry = format!(
            "{} = {{ rev = {quoted_tag}, source = \"{GITHUB}/{}\", sourceKind = \"github\" }}",
            luau_data::key(name),
            release.repository
        );
        let edits = if let Some(dependencies) = package.get("dependencies") {
            let table = table_of(dependencies, "dependencies")?;
            let known = table.get(name).and_then(Value::table);
            match known.and_then(|dependency| dependency.get("rev")) {
                Some(old) => vec![luau_data::replace(old, quoted_tag)],
                None => luau_data::insert(&self.text, table, &[entry]),
            }
        } else {
            let dependencies = format!("dependencies = {{ {entry} }}");
            luau_data::insert(&self.text, package, &[dependencies])
        };
        let text = luau_data::apply(&self.text, edits);
        // Or else the next run would refuse it.
        luau_data::check_parsable(&text)?;
        self.text = text;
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
    let table = table_of(value, "dependencies")?;
    if !table.items.is_empty() {
        return Err("each of its `dependencies` needs a name, as in `pears = {`".to_owned());
    }
    names::checked_dependencies(table.fields.iter().map(|field| {
        let name = field.name.as_str();
        let release = parse_release(table_of(&field.value, name)?);
        Ok((name, release.map_err(|error| format!("`{name}`: {error}"))?))
    }))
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
    let repository = path_on_github(source).and_then(|path| path.parse().ok());
    // Without the address: people also copy one with a password in it.
    repository.ok_or_else(|| {
        format!("its `source` is not the address of a repository, such as `{GITHUB}/example/pears`")
    })
}

fn path_on_github(source: &str) -> Option<&str> {
    let (server, path) = source.split_at_checked(GITHUB.len())?;
    if !server.eq_ignore_ascii_case(GITHUB) {
        return None;
    }
    Some(path.strip_prefix('/')?.trim_end_matches('/'))
}

fn parse_systems(native: &Value) -> Result<BTreeSet<String>, Error> {
    let mistake =
        || "`native` needs a list `systems`, such as { \"x86_64-unknown-linux-gnu\" }".to_owned();
    let systems = table_of(native, "native")?.get("systems");
    let systems = systems.and_then(Value::table).ok_or_else(mistake)?;
    if systems.items.is_empty() || !systems.fields.is_empty() {
        return Err(mistake());
    }
    let names = systems.items.iter().map(Value::text);
    let names: Option<_> = names.map(|name| name.map(str::to_owned)).collect();
    names.ok_or_else(mistake)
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
        assert!(in_dependencies("{ { rev = 1 } }").contains("needs a name"));
        assert!(
            error("return { package = {}, native = { systems = { \"a\", b = \"c\" } } }")
                .contains("needs a list `systems`")
        );
        let secret = PLUMS.replace("github.com", "user:secret@github.com");
        assert!(!error(&secret).contains("secret"));
        assert!(error("return {}").starts_with("loom.config.luau: it has no `package`"));
        assert!(error("return { package = {}, native = {} }").contains("needs a list `systems`"));
    }
}
