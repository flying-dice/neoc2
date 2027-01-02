//! What cargo says about the project whose build script this is.

use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::Value;

use crate::{Outcome, variable};

pub struct Project {
    folder: PathBuf,
    metadata: Value,
}

impl Project {
    pub fn of_build_script() -> Outcome<Self> {
        let folder = PathBuf::from(variable("CARGO_MANIFEST_DIR")?);
        // Which features are on, the metadata cannot know. It is asked twice, since only it knows how they are written.
        let without_features = metadata(&folder, &["--no-deps"])?;
        let project = Self {
            metadata: without_features,
            folder,
        };
        let features = project.active_features().join(",");
        let target = variable("TARGET")?;
        let arguments = [
            "--no-default-features",
            "--features",
            &features,
            "--filter-platform",
            &target,
        ];
        let metadata = metadata(&project.folder, &arguments)?;
        Ok(Self {
            metadata,
            ..project
        })
    }

    /// As its `Cargo.toml` says, with what it has of its workspace.
    pub fn manifest(&self) -> &Value {
        self.package(self.id()).unwrap_or(&Value::Null)
    }

    /// The folder with the `Cargo.toml` of the workspace, which is the project itself if it is in none.
    pub fn workspace(&self) -> &Path {
        let root = self.metadata["workspace_root"].as_str();
        root.map_or(&self.folder, Path::new)
    }

    /// Those that this build has, without `default`.
    pub fn active_features(&self) -> Vec<&str> {
        let features = self.manifest()["features"].as_object();
        let names = features.into_iter().flat_map(|features| features.keys());
        names
            .map(String::as_str)
            .filter(|name| *name != "default")
            .filter(|name| {
                let name = name.to_uppercase().replace('-', "_");
                env::var_os(format!("CARGO_FEATURE_{name}")).is_some()
            })
            .collect()
    }

    /// Where the crate is that the code of the project has by this name. Crates of build scripts and tests do not count.
    pub fn folder_of(&self, crate_name: &str) -> Option<&Path> {
        let used = list(&self.node(self.id())?["deps"])
            .filter(|used| list(&used["dep_kinds"]).any(|kind| kind["kind"].is_null()))
            .find(|used| used["name"] == crate_name)?;
        folder_of(self.package(used["pkg"].as_str()?)?)
    }

    /// Has cargo run the build script again after a change to what the bindings come from: the project's settings, and crates
    /// whose files can change, which are those that are on this computer only.
    pub fn watch(&self, out: &Path) {
        for file in ["build.rs", "Cargo.toml"] {
            watch(&self.folder.join(file));
        }
        for file in ["Cargo.toml", "Cargo.lock"] {
            watch(&self.workspace().join(file));
        }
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
                watch_sources(folder, out);
            }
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

fn metadata(folder: &Path, arguments: &[&str]) -> Outcome<Value> {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args(["metadata", "--format-version=1"]);
    cargo.args(arguments).current_dir(folder);
    let output = cargo.stderr(Stdio::inherit()).output()?;
    if !output.status.success() {
        return Err(format!("`cargo metadata` ended with {}", output.status).into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

/// Everything in a package, since its library and what its build script reads can be anywhere. Not what cargo builds, which changes with
/// each build: cargo marks such a folder with a file. `out` can be in one that is inside of the package.
fn watch_sources(folder: &Path, out: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
        if is_hidden || path.join("CACHEDIR.TAG").exists() {
            continue;
        }
        if out.starts_with(&path) {
            watch_sources(&path, out);
        } else {
            watch(&path);
        }
    }
}

/// Cargo would run the build script each time for a file that is not there.
fn watch(file: &Path) {
    if file.exists() {
        println!("cargo::rerun-if-changed={}", file.display());
    }
}

fn folder_of(package: &Value) -> Option<&Path> {
    Path::new(package["manifest_path"].as_str()?).parent()
}

pub fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}
