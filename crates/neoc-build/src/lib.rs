//! For the `build.rs` of a native module:
//!
//! ```no_run
//! neoc_build::setup();
//! ```
//!
//! After that, `cargo build` is all that is needed. The attribute `neoc_module::module` writes the types into the folder that this prepares,
//! `neoc/PACKAGE` beside the library in cargo's folder `target`, and a script can load the module from there.

mod folder;
mod project;

use std::{
    collections::hash_map::DefaultHasher,
    env,
    error::Error,
    hash::{Hash, Hasher},
    path::PathBuf,
};

use project::Project;

/// Prepares the folder of the module, and tells the attribute where it is.
///
/// Like every build script that says what it depends on, one that calls this only runs again if that has changed. For files that your own
/// script reads, print `cargo::rerun-if-changed`.
pub fn setup() {
    if let Err(error) = try_setup() {
        // Cargo shows each line on its own, and only those that say so.
        for line in error.to_string().lines() {
            println!("cargo::error={line}");
        }
    }
}

fn try_setup() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(variable("OUT_DIR")?);
    let project = Project::read()?;
    let folder = folder::of_module(&out, &variable("TARGET")?, &project)?;
    // Each build has a folder `OUT_DIR` of its own, such as one with other features. This tells whose types are there.
    let mut hasher = DefaultHasher::new();
    out.hash(&mut hasher);
    let marker = format!(".build-{:016x}", hasher.finish());

    // The attribute writes these. If one is gone, cargo builds the library again.
    println!("cargo::rerun-if-changed={}", utf8(&folder.join(&marker))?);
    println!(
        "cargo::rerun-if-changed={}",
        utf8(&folder.join("native.luau"))?
    );
    println!("cargo::rerun-if-changed=Cargo.toml");
    println!("cargo::rustc-env=NEOC_MODULE_FOLDER={}", utf8(&folder)?);
    println!("cargo::rustc-env=NEOC_MODULE_MARKER={marker}");
    println!("cargo::rustc-env=NEOC_MODULE_LIBRARY={}", library()?);
    Ok(())
}

/// How the system that this is built for calls a library, with a `*` for its name.
fn library() -> Result<&'static str, Box<dyn Error>> {
    let system = variable("CARGO_CFG_TARGET_OS")?;
    Ok(match &*system {
        "windows" => "*.dll",
        "macos" => "lib*.dylib",
        _ => "lib*.so",
    })
}

fn variable(name: &str) -> Result<String, String> {
    env::var(name).map_err(|_| format!("there is no `{name}`, so this is no build script of cargo"))
}

fn utf8(path: &std::path::Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("the path {} is not UTF-8", path.display()))
}
