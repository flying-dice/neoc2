//! The functions of a whole crate, which `module-bindgen` of this repository finds and writes. rustc tells it what the crate has, so it
//! needs the version of Rust that it was made for.

mod dependencies;
mod generator;
mod plan_package;
mod profile;
mod toolchain;

use std::{
    collections::hash_map::DefaultHasher,
    env, fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
};

use dependencies::Dependencies;
use generator::Generator;

use crate::{Outcome, cargo_reruns_for};

/// What the files were made from. A build script also runs when nothing of that has changed, as after `cargo check`, and a plan
/// takes long.
const STAMP: &str = "made-from";

/// Writes what the attribute needs of the crate into the folder that this returns. `built` is where cargo builds for all profiles and packages.
pub fn write(crate_name: &str, out: &Path, built: &Path) -> Outcome<PathBuf> {
    toolchain::check()?;
    let project = Dependencies::of_project()?;
    let sources = project.sources(out);
    for source in &sources {
        cargo_reruns_for(source)?;
    }
    // Other projects there can have another commit of this one.
    let mut own = DefaultHasher::new();
    env!("CARGO_MANIFEST_DIR").hash(&mut own);
    let shared = built.join("neoc-build").join(format!("{:x}", own.finish()));
    let generator = Generator::build(&shared)?;

    let folder = out.join("neoc-export");
    let stamp = folder.join(STAMP);
    let made_from = made_from(crate_name, &project, &generator, &sources)?;
    if fs::read_to_string(&stamp).is_ok_and(|before| before == made_from) {
        return Ok(folder);
    }
    fs::create_dir_all(&folder)?;
    if stamp.exists() {
        fs::remove_file(&stamp)?;
    }
    let package = out.join("neoc-plan");
    plan_package::write(&package, &project, crate_name)?;
    generator.write_parts(&package, &folder, crate_name)?;
    fs::write(stamp, made_from)?;
    Ok(folder)
}

/// Another text after a change to any of these, for which cargo runs the build script again too.
fn made_from(
    crate_name: &str,
    project: &Dependencies,
    generator: &Generator,
    sources: &[PathBuf],
) -> Outcome<String> {
    let mut hasher = DefaultHasher::new();
    let settings = ["TARGET", "PROFILE", "CARGO_ENCODED_RUSTFLAGS"].map(env::var_os);
    settings.hash(&mut hasher);
    project.active_features().hash(&mut hasher);
    generator.time()?.hash(&mut hasher);
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    Command::new(rustc)
        .arg("-vV")
        .output()?
        .stdout
        .hash(&mut hasher);
    for source in sources {
        add_times(source, &mut hasher)?;
    }
    Ok(format!("{crate_name} {:x}", hasher.finish()))
}

fn add_times(path: &Path, hasher: &mut DefaultHasher) -> Outcome {
    path.hash(hasher);
    // One that leads nowhere has no time, and cargo says so if it needs it.
    let Ok(about) = path.metadata() else {
        return Ok(());
    };
    if about.is_dir() {
        let entries = fs::read_dir(path)?.map(|entry| entry.map(|entry| entry.path()));
        let mut entries = entries.collect::<Result<Vec<_>, _>>()?;
        entries.sort();
        return entries
            .iter()
            .try_for_each(|entry| add_times(entry, hasher));
    }
    (about.len(), about.modified()?).hash(hasher);
    Ok(())
}

/// Puts the report beside the types.
pub fn copy_report(export: &Path, module: &Path) -> Outcome {
    fs::create_dir_all(module)?;
    fs::copy(export.join("native.md"), module.join("native.md"))?;
    Ok(())
}

/// The crate that `Cargo.toml` names, if it names one.
pub fn wanted(metadata: &serde_json::Value) -> Outcome<Option<String>> {
    match &metadata["neoc"]["export"] {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(name) => Ok(Some(name.clone())),
        _ => Err("write the name of one crate: `export = \"uuid\"`".into()),
    }
}
