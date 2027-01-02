//! What cargo says about the crates that the project uses.

use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::Value;

use crate::{Outcome, variable};

pub struct Dependencies {
    folder: PathBuf,
    metadata: Value,
}

impl Dependencies {
    pub fn of_project() -> Outcome<Self> {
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

    /// Those that this build has, also `default`.
    pub fn active_features(&self) -> Vec<&str> {
        let features = self.manifest()["features"].as_object();
        let names = features.into_iter().flat_map(|features| features.keys());
        names
            .map(String::as_str)
            .filter(|name| {
                let name = name.to_uppercase().replace('-', "_");
                env::var_os(format!("CARGO_FEATURE_{name}")).is_some()
            })
            .collect()
    }

    /// Where the crate is that the code of the project has by this name. Crates of build scripts and tests do not count.
    pub fn folder_of(&self, crate_name: &str) -> Option<&Path> {
        folder_of(self.package(self.id_of(crate_name)?)?)
    }

    fn id_of(&self, crate_name: &str) -> Option<&str> {
        let used = list(&self.node(self.id())?["deps"])
            .filter(|used| list(&used["dep_kinds"]).any(|kind| kind["kind"].is_null()))
            .find(|used| used["name"] == *crate_name.replace('-', "_"))?;
        used["pkg"].as_str()
    }

    /// What the bindings come from and can change: the project's settings, and the crates that are on this computer only.
    pub fn sources(&self, out: &Path) -> Vec<PathBuf> {
        let mut sources = vec![self.folder.join("Cargo.toml")];
        sources.extend(["Cargo.toml", "Cargo.lock"].map(|file| self.workspace().join(file)));
        // Cargo would run the build script each time for a file that is not there.
        sources.retain(|file| file.exists());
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
            if id != self.id()
                && let Some(folder) = self.own_folder(id)
            {
                add_sources(folder, out, &mut sources);
            }
        }
        sources
    }

    /// The folder of a crate that is on this computer only.
    pub fn own_folder(&self, id: &str) -> Option<&Path> {
        let package = self.package(id)?;
        package["source"].is_null().then(|| folder_of(package))?
    }

    /// Cargo builds a crate once, with what all that use it ask for. So `luau-vm`, which only the plan has, can turn on more in the exported crate
    /// than the project has, and the library would not compile.
    pub fn check_features(&self, plan: &Path, crate_name: &str) -> Outcome {
        let Some(id) = self.id_of(crate_name) else {
            return Ok(());
        };
        let about = self.package(id).unwrap_or(&Value::Null);
        let named =
            [&about["name"], &about["version"]].map(|part| part.as_str().unwrap_or_default());
        let named = format!("{} v{}", named[0], named[1]);
        let features = self.active_features().join(",");
        let of_project = [
            "--package",
            self.id(),
            "--no-default-features",
            "--features",
            &features,
        ];
        let own = features_in(&tree(&self.folder, &of_project)?, &named);
        let planned = features_in(&tree(plan, &[])?, &named);
        let more: Vec<_> = planned.difference(&own).map(String::as_str).collect();
        if more.is_empty() {
            return Ok(());
        }
        Err(format!(
            "give `{crate_name}` the features `{}` in Cargo.toml: to plan it turns them on, so scripts would get what this project does not have",
            more.join("`, `")
        )
        .into())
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

/// The crates that a library uses directly, each with the features that it has when cargo builds the library. The metadata would also
/// count what tests and build scripts turn on.
fn tree(folder: &Path, arguments: &[&str]) -> Outcome<String> {
    let mut cargo = cargo("tree", folder);
    cargo.args(["--edges=normal,no-proc-macro", "--depth=1", "--prefix=none"]);
    cargo.args([
        "--no-dedupe",
        "--format={p}\t{f}",
        "--target",
        &variable("TARGET")?,
    ]);
    Ok(String::from_utf8(answer(cargo.args(arguments))?)?)
}

/// Those that are on in the crate, which `named` is as in `pears v1.0.0`. Behind it, a line can say where the crate is.
fn features_in(tree: &str, named: &str) -> BTreeSet<String> {
    let lines = tree.lines().filter_map(|line| line.split_once('\t'));
    let of_crate = lines.filter(|(package, _)| {
        let behind = package.strip_prefix(named);
        behind.is_some_and(|behind| behind.is_empty() || behind.starts_with(' '))
    });
    let features = of_crate.flat_map(|(_, features)| features.split(','));
    let features = features.filter(|feature| !feature.is_empty());
    features.map(str::to_owned).collect()
}

fn metadata(folder: &Path, arguments: &[&str]) -> Outcome<Value> {
    let mut cargo = cargo("metadata", folder);
    cargo.arg("--format-version=1").args(arguments);
    Ok(serde_json::from_slice(&answer(&mut cargo)?)?)
}

fn cargo(command: &str, folder: &Path) -> Command {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.arg(command).current_dir(folder);
    cargo
}

fn answer(cargo: &mut Command) -> Outcome<Vec<u8>> {
    let output = cargo.stderr(Stdio::inherit()).output()?;
    if !output.status.success() {
        return Err(format!("{cargo:?} ended with {}", output.status).into());
    }
    Ok(output.stdout)
}

/// Everything in a package, since its library and what its build script reads can be anywhere. Not what cargo builds, which changes with
/// each build: cargo marks such a folder with a file. `out` can be in one that is inside of the package.
fn add_sources(folder: &Path, out: &Path, sources: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
        if is_hidden || path.join("CACHEDIR.TAG").exists() {
            continue;
        }
        if out.starts_with(&path) {
            add_sources(&path, out, sources);
        } else {
            sources.push(path);
        }
    }
}

fn folder_of(package: &Value) -> Option<&Path> {
    Path::new(package["manifest_path"].as_str()?).parent()
}

pub fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}
