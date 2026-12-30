use std::{collections::BTreeSet, path::Path};

use neoc_module::needs;
pub use neoc_packages::luau_data::FILE;
use neoc_packages::luau_data::{self, Table, Value};

use crate::{
    Error,
    github::GITHUB,
    names::{self, Dependencies},
    release::Repository,
    source::{Source, on_github},
};

/// The `loom.config.luau` of a project or a package. Changing it keeps its comments and its order.
pub struct Manifest {
    text: String,
    /// What the package calls itself.
    pub name: Option<String>,
    pub version: Option<String>,
    pub dependencies: Dependencies,
    /// The systems that the package has a native module for.
    pub systems: BTreeSet<String>,
    /// What those need of the program that loads them.
    pub needs: BTreeSet<String>,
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
            version: None,
            dependencies: Dependencies::new(),
            systems: BTreeSet::new(),
            needs: BTreeSet::new(),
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
        let version = package.get("version").and_then(Value::text);
        let native = file.get("native").map(parse_native).transpose()?;
        let (systems, needs) = native.unwrap_or_default();
        Ok(Self {
            text: text.to_owned(),
            name: name.transpose()?.map(str::to_owned),
            version: version.map(str::to_owned),
            dependencies: dependencies.transpose()?.unwrap_or_default(),
            systems,
            needs,
        })
    }

    pub fn set_dependency(&mut self, name: &str, source: &Source) -> Result<(), Error> {
        let file = luau_data::parse(&self.text)?;
        let package = package_in(&file)?;
        // Lute has only a form for GitHub. The others are written as in Bun.
        let (value, tag) = match source.on_github() {
            Some((repository, Some(revision))) => {
                let tag = format!("\"{revision}\"");
                let table = format!(
                    "{{ rev = {tag}, source = \"{GITHUB}/{repository}\", sourceKind = \"github\" }}"
                );
                (table, Some(tag))
            }
            _ => (format!("\"{}\"", source.text()), None),
        };
        let edits = if let Some(dependencies) = package.get("dependencies") {
            let table = table_of(dependencies, "dependencies")?;
            let known = table.get(name);
            let is_known_here = self
                .dependencies
                .get(name)
                .is_some_and(|known| known.is_same_package(source));
            let old_tag = known.and_then(Value::table);
            let old_tag = old_tag.and_then(|dependency| dependency.get("rev"));
            match (known, old_tag, tag) {
                (Some(_), Some(old), Some(tag)) if is_known_here => {
                    vec![luau_data::replace(old, tag)]
                }
                (Some(old), ..) => vec![luau_data::replace(old, value)],
                (None, ..) => {
                    let entry = format!("{} = {value}", luau_data::key(name));
                    luau_data::insert(&self.text, table, &[entry])
                }
            }
        } else {
            let dependencies = format!("dependencies = {{ {} = {value} }}", luau_data::key(name));
            luau_data::insert(&self.text, package, &[dependencies])
        };
        let text = luau_data::apply(&self.text, edits);
        // Or else the next run would refuse it.
        luau_data::check_parsable(&text)?;
        self.text = text;
        self.dependencies.insert(name.to_owned(), source.clone());
        Ok(())
    }

    /// Fails if the host does not have all that the native modules of this package need.
    pub fn check_offered(&self, source: &Source, offered: &[&str]) -> Result<(), Error> {
        let needs = self.needs.iter().map(String::as_str);
        match needs::refusal(needs, offered) {
            Some(reason) => Err(format!("`{source}`: {reason}")),
            None => Ok(()),
        }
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
        let source = match field.value.text() {
            Some(text) => text.parse(),
            None => parse_table(table_of(&field.value, name)?),
        };
        Ok((name, source.map_err(|error| format!("`{name}`: {error}"))?))
    }))
}

/// The form of Lute, which takes a tag, a branch or a commit too.
fn parse_table(dependency: &Table) -> Result<Source, Error> {
    let text = |key| {
        let value = dependency.get(key).and_then(Value::text);
        value.ok_or_else(|| format!("it needs a text `{key}`"))
    };
    let kind = text("sourceKind")?;
    if kind != "github" {
        return Err(format!(
            "neoc knows only the `sourceKind` \"github\", not \"{kind}\". Write anything else as one text, such as \"git+https://example.com/pears.git\""
        ));
    }
    on_github(parse_source(text("source")?)?, Some(text("rev")?))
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

/// The systems, and what the native modules need.
fn parse_native(native: &Value) -> Result<(BTreeSet<String>, BTreeSet<String>), Error> {
    let table = table_of(native, "native")?;
    Ok((parse_systems(table)?, luau_data::needs(table)?))
}

fn parse_systems(native: &Table) -> Result<BTreeSet<String>, Error> {
    let mistake =
        || "`native` needs a list `systems`, such as { \"x86_64-unknown-linux-gnu\" }".to_owned();
    let systems = native.get("systems");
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
            let source = release.parse().unwrap();
            manifest.set_dependency(name, &source).unwrap();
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
    fn a_dependency_changes_between_the_forms_of_lute_and_bun() {
        let mut manifest = parse(PLUMS).unwrap();
        let line = |manifest: &Manifest| {
            let line = manifest.text().lines().find(|line| line.contains("plums"));
            line.unwrap().trim().to_owned()
        };
        for (source, expected) in [
            ("../plums", "plums = \"file:../plums\", -- old"),
            (
                "git@example.com:plums.git#main",
                "plums = \"git@example.com:plums.git#main\", -- old",
            ),
            (
                "github:b/plums#main",
                "plums = { rev = \"main\", source = \"https://github.com/b/plums\", sourceKind = \"github\" }, -- old",
            ),
            ("github:b/plums", "plums = \"github:b/plums\", -- old"),
            (
                "b/plums@v2.0.0",
                "plums = { rev = \"v2.0.0\", source = \"https://github.com/b/plums\", sourceKind = \"github\" }, -- old",
            ),
        ] {
            let source: Source = source.parse().unwrap();
            manifest.set_dependency("plums", &source).unwrap();
            assert_eq!(line(&manifest), expected);
            assert_eq!(
                parse(manifest.text()).unwrap().dependencies["plums"],
                source
            );
        }
        let branch = parse(&PLUMS.replace("v1.0.0", "main")).unwrap();
        assert_eq!(branch.dependencies["plums"].text(), "github:a/plums#main");
    }

    #[test]
    fn a_manifest_without_dependencies_gets_them() {
        for mut manifest in [
            Manifest::new("shop"),
            parse("return { package = { name = \"shop\" } }").unwrap(),
        ] {
            let release: Source = "a/pears@v2.0.0".parse().unwrap();
            manifest.set_dependency("pears", &release).unwrap();
            let read = parse(manifest.text()).unwrap();
            assert_eq!(read.name.as_deref(), Some("shop"));
            assert_eq!(read.dependencies["pears"], release);
        }
    }

    #[test]
    fn a_native_module_can_say_what_it_needs() {
        let native = |needs: &str| {
            format!("return {{ package = {{}}, native = {{ systems = {{ \"a\" }}{needs} }} }}")
        };
        assert!(parse(&native("")).unwrap().needs.is_empty());
        let manifest = parse(&native(", needs = { \"objects\", \"spawn\" }")).unwrap();
        let source: Source = "a/pears@v1.0.0".parse().unwrap();
        assert!(manifest.check_offered(&source, &needs::all()).is_ok());
        let error = manifest.check_offered(&source, &["objects"]).unwrap_err();
        assert!(error.starts_with("`a/pears@v1.0.0`: it needs"), "{error}");
        let error = parse(&native(", needs = \"spawn\"")).err().unwrap();
        assert!(
            error.contains("`needs` in `native` is not a list"),
            "{error}"
        );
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
        assert!(error(&PLUMS.replace("v1.0.0", "a b")).contains("`a b` is not the name"));
        assert!(in_dependencies("{ pears = \"a/pears\" }").contains("`pears`: `a/pears` has no"));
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
