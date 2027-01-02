//! The package that the generator plans. It has the dependencies, features, patches and profile of the project, so cargo chooses the same crates with the
//! same features for both. The project itself cannot be it, because its build waits for the bindings, and because it would need `luau-vm`.

use std::{env, fs, io, path::Path};

use serde_json::{Map, Value, json};

use super::{
    dependencies::{Dependencies, list},
    profile,
};
use crate::{Outcome, variable};

/// They come with rustc.
const OF_RUST: [&str; 3] = ["std", "core", "alloc"];
const NEOC_MODULE: &str = "neoc-module";

/// Sets the folder up for the crate that the project has by this name.
pub fn write(folder: &Path, project: &Dependencies, crate_name: &str) -> Outcome {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()?;
    let neoc_module = project.folder_of(&NEOC_MODULE.replace('-', "_"));
    let neoc_module = neoc_module.ok_or_else(|| {
        format!(
            "the project needs `{NEOC_MODULE}` in its `dependencies`, from where it has neoc-build"
        )
    })?;
    if neoc_module.canonicalize()? != crates.join(NEOC_MODULE) {
        return Err(format!(
            "`{NEOC_MODULE}` and neoc-build have to be of the same commit, but are in {} and {}",
            neoc_module.display(),
            env!("CARGO_MANIFEST_DIR")
        )
        .into());
    }
    let is_there = project.folder_of(&crate_name.replace('-', "_")).is_some();
    if !is_there && !OF_RUST.contains(&crate_name) {
        return Err(format!(
            "the project does not use a crate `{crate_name}`: run `cargo add {crate_name}`, or correct its name in `export`. \
             If it is optional, its feature is not on"
        )
        .into());
    }

    fs::create_dir_all(folder.join(".cargo"))?;
    let manifest = manifest(project, &crates)?;
    fs::write(folder.join("Cargo.toml"), toml::to_string(&manifest)?)?;
    fs::write(folder.join("lib.rs"), "")?;
    let settings = settings(project, folder)?;
    fs::write(
        folder.join(".cargo/config.toml"),
        toml::to_string(&settings)?,
    )?;
    // So that it has the versions of the project, of the crates that the crate uses too.
    let lock_file = project.workspace().join("Cargo.lock");
    match fs::copy(lock_file, folder.join("Cargo.lock")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn manifest(project: &Dependencies, crates: &Path) -> Outcome<Value> {
    let of_project = project.manifest();
    let declared =
        || list(&of_project["dependencies"]).filter(|declared| declared["kind"].is_null());

    let mut dependencies = Map::new();
    let mut for_systems = Map::new();
    for declared in declared() {
        let all = match declared["target"].as_str() {
            None => &mut dependencies,
            Some(system) => {
                let system = for_systems
                    .entry(system)
                    .or_insert_with(|| json!({ "dependencies": {} }));
                system["dependencies"]
                    .as_object_mut()
                    .ok_or("a system has no dependencies")?
            }
        };
        all.insert(key(declared).into(), dependency(declared)?);
    }
    let luau_vm = crates.join("luau-vm");
    dependencies.insert("luau-vm".into(), json!({ "path": text(&luau_vm)? }));

    let keys: Vec<_> = declared().map(key).collect();
    let turned_on = turned_on(&of_project["features"], &project.active_features(), &keys);

    let workspace = fs::read_to_string(project.workspace().join("Cargo.toml"))?;
    let workspace: toml::Table = workspace.parse()?;
    let out = variable("OUT_DIR")?;
    let is_release = variable("PROFILE")? == "release";
    let mut package = json!({
        "name": "neoc-build-plan",
        "version": "0.0.0",
        "edition": "2024",
    });
    let left_out = &of_project["metadata"]["module-bindgen"];
    if !left_out.is_null() {
        package["metadata"] = json!({ "module-bindgen": left_out });
    }
    Ok(json!({
        "package": package,
        "lib": { "path": "lib.rs" },
        // The generator turns on no others.
        "features": { "default": turned_on },
        "dependencies": dependencies,
        "target": for_systems,
        "patch": patches(&workspace, project, crates)?,
        "profile": profile::of_build(&workspace, Path::new(&out), is_release),
        // It can lie inside of the project, and is none of its members.
        "workspace": {},
    }))
}

/// What the project calls the crate in `Cargo.toml`.
fn key(declared: &Value) -> &str {
    let name = declared["rename"].as_str().or(declared["name"].as_str());
    name.unwrap_or_default()
}

/// A dependency as in `Cargo.toml`, from what cargo's metadata says of it.
fn dependency(declared: &Value) -> Outcome<Value> {
    let mut dependency = json!({
        "features": declared["features"],
        "default-features": declared["uses_default_features"],
        "optional": declared["optional"],
    });
    // `*` stands for none too, as for a crate that is only on this computer. Cargo would take no `1.0.0-beta` for it, but wants a version of
    // what is in a registry.
    let is_in_registry = declared["path"].is_null() && git_address(declared).is_none();
    if declared["req"] != "*" || is_in_registry {
        dependency["version"] = declared["req"].clone();
    }
    // Only then: with it, the code would have the crate by the name of its package, also if its library has another one.
    if !declared["rename"].is_null() {
        dependency["package"] = declared["name"].clone();
    }
    if let Some(path) = declared["path"].as_str() {
        dependency["path"] = path.into();
    } else if let Some(git) = git_address(declared) {
        let (address, commit) = git.split_once('?').unwrap_or((git, ""));
        dependency["git"] = address.into();
        // As in `branch=main`.
        if let Some((kind, name)) = commit.split_once('=') {
            dependency[kind] = decoded(name)?.into();
        }
    } else if let Some(registry) = declared["registry"].as_str() {
        dependency["registry-index"] = registry.into();
    }
    Ok(dependency)
}

/// With `?branch=`, `?tag=` or `?rev=` behind it, if the project names one.
fn git_address(declared: &Value) -> Option<&str> {
    declared["source"].as_str()?.strip_prefix("git+")
}

/// Cargo writes the name of a branch as in an address, such as `feat%2Fpears`.
fn decoded(name: &str) -> Outcome<String> {
    let mut bytes = Vec::new();
    let mut rest = name.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let digits = [rest.next(), rest.next()].map(Option::unwrap_or_default);
                u8::from_str_radix(std::str::from_utf8(&digits)?, 16)?
            }
            b'+' => b' ',
            other => other,
        });
    }
    Ok(String::from_utf8(bytes)?)
}

/// What the active features of the project turn on in crates, such as `dep:pears` and `pears/ripe`. Not what is for crates of the build
/// script or the tests, which the plan does not have. Names of other features are left out, since those are active too.
fn turned_on<'a>(features: &'a Value, active: &[&str], keys: &[&str]) -> Vec<&'a str> {
    let of_active = active.iter().flat_map(|name| list(&features[name]));
    let is_of_code = |feature: &&str| {
        let name = match feature.split_once('/') {
            Some((name, _)) => name.trim_end_matches('?'),
            None => feature.strip_prefix("dep:").unwrap_or_default(),
        };
        keys.contains(&name)
    };
    of_active
        .filter_map(Value::as_str)
        .filter(is_of_code)
        .collect()
}

/// Those of the workspace. Cargo's metadata does not have them.
fn patches(workspace: &toml::Table, project: &Dependencies, crates: &Path) -> Outcome<Value> {
    let mut patches = match workspace.get("patch") {
        Some(patches) => serde_json::to_value(patches)?,
        None => json!({}),
    };
    let crates_of_sources = patches.as_object_mut().into_iter().flatten();
    for (_, patched) in crates_of_sources {
        for (_, patched) in patched.as_object_mut().into_iter().flatten() {
            if let Some(path) = patched["path"].as_str() {
                let path = project.workspace().join(path);
                patched["path"] = text(&path)?.into();
            }
        }
    }
    // `luau-vm` has it by its path. Otherwise the plan would have it twice.
    let declared = list(&project.manifest()["dependencies"]);
    for declared in declared.filter(|declared| declared["name"] == NEOC_MODULE) {
        if let Some(git) = git_address(declared) {
            let address = git.split('?').next().unwrap_or_default();
            patches[address][NEOC_MODULE] = json!({ "path": text(&crates.join(NEOC_MODULE))? });
        }
    }
    Ok(patches)
}

/// Nothing is linked, so the C++ of Luau need not be compiled.
fn settings(project: &Dependencies, folder: &Path) -> Outcome<Value> {
    let mut settings = json!({
        "target": { variable("TARGET")?: { "luau": { "rustc-link-lib": [] } } },
    });
    // Cargo finds the settings of the folders around the plan. Those of the project are not there if `CARGO_TARGET_DIR` leads away.
    let project = Path::new(
        project.manifest()["manifest_path"]
            .as_str()
            .unwrap_or_default(),
    );
    let around_project = project.ancestors().skip(1);
    let missing: Vec<_> = around_project
        .filter(|around| !folder.starts_with(around))
        .map(|around| around.join(".cargo/config.toml"))
        .filter(|file| file.exists())
        .collect();
    if !missing.is_empty() {
        // The last one counts most, which is the nearest.
        let files: Outcome<Vec<_>> = missing.iter().rev().map(|file| text(file)).collect();
        settings["include"] = json!(files?);
    }
    Ok(settings)
}

fn text(path: &Path) -> Outcome<&str> {
    path.to_str()
        .ok_or_else(|| format!("{} is not Unicode", path.display()).into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{decoded, dependency, turned_on};

    #[test]
    fn a_dependency_keeps_where_it_comes_from() {
        let declared = |source: &str| {
            json!({
                "name": "pears", "req": "^1", "features": ["ripe"], "uses_default_features": false,
                "optional": true, "source": source,
            })
        };
        let of_git = dependency(&declared(
            "git+https://example.com/pears.git?branch=feat%2Fgreen",
        ));
        let expected = json!({
            "version": "^1", "features": ["ripe"], "default-features": false, "optional": true,
            "git": "https://example.com/pears.git", "branch": "feat/green",
        });
        assert_eq!(of_git.unwrap(), expected);
        let of_registry = dependency(&declared(
            "registry+https://github.com/rust-lang/crates.io-index",
        ));
        assert_eq!(of_registry.unwrap()["git"], json!(null));
    }

    #[test]
    fn only_a_crate_of_a_registry_needs_a_version() {
        let registry = "registry+https://github.com/rust-lang/crates.io-index";
        for (source, path, version) in [
            (None, Some("/pears"), None),
            (Some("git+https://example.com/pears.git"), None, None),
            (Some(registry), None, Some(json!("*"))),
        ] {
            let declared = json!({
                "name": "pears", "req": "*", "features": [], "uses_default_features": true,
                "optional": false, "source": source, "path": path,
            });
            let found = dependency(&declared).unwrap();
            assert_eq!(found.get("version"), version.as_ref());
        }
    }

    #[test]
    fn a_broken_address_is_an_error() {
        assert!(decoded("a%2").is_err());
        assert!(decoded("a%zz").is_err());
    }

    #[test]
    fn only_what_this_build_has_in_its_code_is_turned_on() {
        let features = json!({
            "default": ["sale", "dep:pears"],
            "sale": ["default", "pears/ripe", "my-figs?/ripe", "dep:cc", "cc/parallel"],
            "other": ["my-figs/dried"],
        });
        let found = turned_on(&features, &["default", "sale"], &["pears", "my-figs"]);
        assert_eq!(found, ["dep:pears", "pears/ripe", "my-figs?/ripe"]);
    }
}
