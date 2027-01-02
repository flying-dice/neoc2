//! The package that the generator plans: nothing but the crate, and what the generator needs beside it. The project itself cannot be
//! it, because its build waits for the bindings, and because it would need `luau-vm`.

use std::{fs, io, path::Path};

use serde_json::{Map, json};

use crate::{Outcome, project::Project, variable};

/// They come with rustc.
const OF_RUST: [&str; 3] = ["std", "core", "alloc"];
const NEOC_MODULE: &str = "neoc-module";

pub fn write(folder: &Path, project: &Project, crate_name: &str) -> Outcome {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()?;
    let used = project.dependencies();
    let neoc_module = used.iter().find(|used| used.package == NEOC_MODULE);
    let neoc_module = neoc_module.ok_or_else(|| {
        format!(
            "the project needs `{NEOC_MODULE}` in its `dependencies`, from where it has neoc-build"
        )
    })?;
    if neoc_module.folder.canonicalize()? != crates.join(NEOC_MODULE) {
        return Err(format!(
            "`{NEOC_MODULE}` and neoc-build have to be of the same commit, but are in {} and {}",
            neoc_module.folder.display(),
            env!("CARGO_MANIFEST_DIR")
        )
        .into());
    }
    let is_there = used
        .iter()
        .any(|used| used.name == crate_name.replace('-', "_"));
    if !is_there && !OF_RUST.contains(&crate_name) {
        return Err(format!(
            "the project does not use a crate `{crate_name}`: run `cargo add {crate_name}`, or correct its name in build.rs"
        )
        .into());
    }
    let luau_vm = crates.join("luau-vm");
    let mut dependencies = Map::new();
    dependencies.insert("luau-vm".into(), json!({ "path": text(&luau_vm)? }));
    // All of them, since each can turn on features of the crate.
    for used in &used {
        dependencies.insert(
            used.key.into(),
            json!({
                "package": used.package,
                "path": text(used.folder)?,
                "features": used.features,
                "default-features": used.has_default_features,
            }),
        );
    }
    let mut package = json!({ "name": "neoc-build-plan", "version": "0.0.0", "edition": "2024" });
    if !project.left_out().is_null() {
        package["metadata"] = json!({ "module-bindgen": project.left_out() });
    }
    let manifest = json!({
        "package": package,
        "lib": { "path": "lib.rs" },
        "dependencies": dependencies,
        // It lies inside of the project, and is none of its members.
        "workspace": {},
    });
    fs::create_dir_all(folder.join(".cargo"))?;
    fs::write(folder.join("Cargo.toml"), toml::to_string(&manifest)?)?;
    fs::write(folder.join("lib.rs"), "")?;
    // Nothing is linked, so the C++ of Luau need not be compiled.
    let settings = json!({
        "target": { variable("TARGET")?: { "luau": { "rustc-link-lib": [] } } },
    });
    fs::write(
        folder.join(".cargo/config.toml"),
        toml::to_string(&settings)?,
    )?;
    // So that it has the versions of the project, of the crates that the crate uses too.
    match fs::copy(project.lock_file(), folder.join("Cargo.lock")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn text(path: &Path) -> Outcome<&str> {
    path.to_str()
        .ok_or_else(|| format!("{} is not Unicode", path.display()).into())
}
