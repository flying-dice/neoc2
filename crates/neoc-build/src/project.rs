//! What cargo says about the project.

use std::{env, error::Error, path::PathBuf, process::Command};

use serde_json::Value;

pub struct Project {
    pub package: String,
    /// Where cargo puts what it has built.
    pub target: PathBuf,
    /// Where it builds, if that is a folder of its own.
    pub build: Option<PathBuf>,
}

impl Project {
    pub fn read() -> Result<Self, Box<dyn Error>> {
        let manifest = PathBuf::from(super::variable("CARGO_MANIFEST_DIR")?).join("Cargo.toml");
        let mut cargo = Command::new(env::var_os("CARGO").unwrap_or("cargo".into()));
        // It reads files only.
        cargo.args(["metadata", "--no-deps", "--format-version=1", "--offline"]);
        cargo.arg("--manifest-path").arg(&manifest);
        let output = cargo.output()?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into());
        }
        let metadata: Value = serde_json::from_slice(&output.stdout)?;
        let package = super::variable("CARGO_PKG_NAME")?;
        if !makes_a_library(&metadata, &package) {
            let message = "neoc loads a library: write `crate-type = [\"cdylib\"]` under `[lib]` in `Cargo.toml`";
            return Err(message.into());
        }
        let folder = |name: &str| metadata[name].as_str().map(PathBuf::from);
        Ok(Self {
            package,
            target: folder("target_directory").ok_or("cargo names no target folder")?,
            build: folder("build_directory"),
        })
    }
}

/// Names of packages are different in a workspace.
fn makes_a_library(metadata: &Value, package: &str) -> bool {
    let list = |of: &Value| of.as_array().cloned().unwrap_or_default();
    let packages = list(&metadata["packages"]);
    let own = packages.iter().filter(|one| one["name"] == package);
    let targets = own.flat_map(|one| list(&one["targets"]));
    let mut kinds = targets.flat_map(|target| list(&target["crate_types"]));
    kinds.any(|kind| kind == "cdylib")
}
