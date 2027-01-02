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
    io,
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
    let watched = Watched::read(&folder, &project)?;
    let before = fs::read_to_string(&stamp).unwrap_or_default();
    if before == format!("{made_from} {:x}", watched.state()?) {
        return watched.tell_cargo().map(|()| folder);
    }
    fs::create_dir_all(&folder)?;
    if stamp.exists() {
        fs::remove_file(&stamp)?;
    }
    let package = out.join("neoc-plan");
    plan_package::write(&package, &project, crate_name)?;
    project.check_features(&package, crate_name)?;
    generator.write_parts(&package, &folder, crate_name)?;
    // Other crates can have other build scripts.
    let watched = Watched::read(&folder, &project)?;
    fs::write(stamp, format!("{made_from} {:x}", watched.state()?))?;
    watched.tell_cargo().map(|()| folder)
}

/// What the build scripts of the crates depend on, as they say in the file `watched` of the generator. They can change what a crate has.
#[derive(Default)]
struct Watched {
    variables: Vec<String>,
    /// Only of crates on this computer, since others never change.
    files: Vec<PathBuf>,
}

impl Watched {
    fn read(folder: &Path, project: &Dependencies) -> Outcome<Self> {
        let mut watched = Self::default();
        let lines = match fs::read_to_string(folder.join("watched")) {
            // Nothing is planned yet.
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(watched),
            lines => lines?,
        };
        for (package, said) in lines.lines().filter_map(|line| line.split_once('\t')) {
            if let Some(name) = said.strip_prefix("rerun-if-env-changed=") {
                watched.variables.push(name.to_owned());
            } else if let Some(file) = said.strip_prefix("rerun-if-changed=")
                && let Some(folder) = project.own_folder(package)
            {
                // Cargo would run the build script each time for one that is not there.
                let file = folder.join(file);
                watched.files.extend(file.exists().then_some(file));
            }
        }
        Ok(watched)
    }

    fn state(&self) -> Outcome<u64> {
        let mut hasher = DefaultHasher::new();
        for name in &self.variables {
            (name, env::var_os(name)).hash(&mut hasher);
        }
        for file in &self.files {
            add_times(file, &mut hasher)?;
        }
        Ok(hasher.finish())
    }

    fn tell_cargo(&self) -> Outcome {
        for name in &self.variables {
            println!("cargo::rerun-if-env-changed={name}");
        }
        for file in &self.files {
            cargo_reruns_for(file)?;
        }
        Ok(())
    }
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

/// The crate that `Cargo.toml` names, if it names one.
pub fn wanted(metadata: &serde_json::Value) -> Outcome<Option<String>> {
    match &metadata["neoc"]["export"] {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::String(name) => Ok(Some(name.clone())),
        _ => Err("write the name of one crate: `export = \"uuid\"`".into()),
    }
}
