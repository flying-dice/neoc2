//! What cargo says about the project whose build script this is.

use std::{
    collections::BTreeSet,
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::Value;

use crate::{Outcome, variable};

pub struct Project {
    pub folder: PathBuf,
    metadata: Value,
}

/// A crate that the project uses, in the version that cargo has chosen, and declared as the project does.
pub struct Dependency<'a> {
    /// Its name in the code of the project.
    pub name: &'a str,
    /// What the project calls it in `Cargo.toml`.
    pub key: &'a str,
    /// Its name in `Cargo.toml` of its own.
    pub package: &'a str,
    pub folder: &'a Path,
    pub features: Vec<&'a str>,
    pub has_default_features: bool,
}

impl Project {
    pub fn of_build_script() -> Outcome<Self> {
        let folder = PathBuf::from(variable("CARGO_MANIFEST_DIR")?);
        let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cargo.args(["metadata", "--format-version=1", "--filter-platform"]);
        cargo.arg(variable("TARGET")?).current_dir(&folder);
        let output = cargo.stderr(Stdio::inherit()).output()?;
        if !output.status.success() {
            return Err(format!("`cargo metadata` ended with {}", output.status).into());
        }
        let metadata = serde_json::from_slice(&output.stdout)?;
        Ok(Self { folder, metadata })
    }

    /// Where cargo keeps which version of each crate the project has.
    pub fn lock_file(&self) -> PathBuf {
        let root = self.metadata["workspace_root"].as_str();
        root.map_or(self.folder.clone(), PathBuf::from)
            .join("Cargo.lock")
    }

    /// What the project leaves out, as `module-bindgen` reads it, or `null`.
    pub fn left_out(&self) -> &Value {
        self.package(self.id()).map_or(
            &Value::Null,
            |package| &package["metadata"]["module-bindgen"],
        )
    }

    /// Those of its code. Crates of build scripts and tests do not count.
    ///
    /// The features are only what the project asks for. Cargo's metadata also says which are on, but for all members of a
    /// workspace together, with the default ones of each, and a build has others.
    pub fn dependencies(&self) -> Vec<Dependency<'_>> {
        let is_of_code =
            |dependency: &&Value| list(&dependency["dep_kinds"]).any(|kind| kind["kind"].is_null());
        let node = self.node(self.id());
        let used = node.into_iter().flat_map(|node| list(&node["deps"]));
        used.filter(is_of_code)
            .filter_map(|used| self.as_declared(used))
            .collect()
    }

    /// There can be several declarations of one crate, such as for a system.
    fn as_declared<'a>(&'a self, used: &'a Value) -> Option<Dependency<'a>> {
        let name = used["name"].as_str()?;
        let package = self.package(used["pkg"].as_str()?)?;
        let declared: Vec<_> = list(&self.package(self.id())?["dependencies"])
            .filter(|declared| declared["kind"].is_null() && declared["name"] == package["name"])
            .filter(|declared| {
                let other_name = declared["rename"].as_str();
                other_name.is_none_or(|other| other.replace('-', "_") == name)
            })
            .collect();
        let package_name = package["name"].as_str()?;
        Some(Dependency {
            name,
            key: declared.first()?["rename"].as_str().unwrap_or(package_name),
            package: package_name,
            folder: folder_of(package)?,
            features: declared
                .iter()
                .flat_map(|declared| list(&declared["features"]))
                .filter_map(Value::as_str)
                .collect(),
            has_default_features: declared
                .iter()
                .any(|declared| declared["uses_default_features"] == true),
        })
    }

    /// Has cargo run the build script again after a change to what the bindings come from: the project's settings, and crates
    /// whose files can change, which are those that are on this computer only.
    pub fn watch(&self) {
        let mut files = BTreeSet::from([
            self.folder.join("build.rs"),
            self.folder.join("Cargo.toml"),
            self.lock_file(),
        ]);
        let mut open = vec![self.id()];
        let mut seen = BTreeSet::new();
        while let Some(id) = open.pop() {
            if !seen.insert(id) {
                continue;
            }
            let dependencies = self.node(id).map(|node| &node["dependencies"]);
            open.extend(
                dependencies
                    .into_iter()
                    .flat_map(list)
                    .filter_map(Value::as_str),
            );
            if let Some(package) = self.package(id)
                && package["source"].is_null()
                && id != self.id()
                && let Some(folder) = folder_of(package)
            {
                files.insert(folder.join("Cargo.toml"));
                files.insert(folder.join("src"));
            }
        }
        for file in files.iter().filter(|file| file.exists()) {
            println!("cargo::rerun-if-changed={}", file.display());
        }
    }

    fn id(&self) -> &str {
        let manifest = self.folder.join("Cargo.toml");
        list(&self.metadata["packages"])
            .find(|package| package["manifest_path"].as_str().map(Path::new) == Some(&manifest))
            .and_then(|package| package["id"].as_str())
            .unwrap_or_default()
    }

    fn node(&self, id: &str) -> Option<&Value> {
        list(&self.metadata["resolve"]["nodes"]).find(|node| node["id"] == id)
    }

    fn package(&self, id: &str) -> Option<&Value> {
        list(&self.metadata["packages"]).find(|package| package["id"] == id)
    }
}

fn folder_of(package: &Value) -> Option<&Path> {
    Path::new(package["manifest_path"].as_str()?).parent()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}
