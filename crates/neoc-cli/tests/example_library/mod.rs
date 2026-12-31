//! The examples of `neoc-module`, and the module `cellar` beside this file, as packages of a project.

// Each test uses another part of it.
#![allow(dead_code)]

mod luau_files;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
};

use luau_files::luau_files;
use serde_json::Value;

const WORKSPACE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");

/// Makes the folder the package of this example, with its library and the Luau files that are beside it.
pub fn write_package(folder: &Path, example: &str) {
    let [init, types] = luau_files(example);
    write(folder, types, &example_of_neoc_module(example));
    fs::write(folder.join("init.luau"), init).unwrap();
}

/// Makes the folder a native module without any other Luau, which scripts load as `native` in it. `pears` has functions that only calculate. The
/// name of the folder is the one that a permission is for.
pub fn write_native_module(folder: &Path, example: &str) {
    write(folder, "return nil", &example_of_neoc_module(example));
}

/// Makes the folder the module `cellar`, which is for the disk. As [`write_native_module`].
pub fn write_cellar(folder: &Path) {
    write(folder, "return nil", &library("cellar", build_cellar));
}

fn write(folder: &Path, types: &str, library: &Path) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("native.luau"), types).unwrap();
    fs::copy(library, folder.join(neoc_module::files::library())).unwrap();
}

fn example_of_neoc_module(example: &str) -> PathBuf {
    library(example, || build_example(example))
}

/// Where this library is, which is built once.
fn library(name: &str, build: impl FnOnce() -> PathBuf) -> PathBuf {
    static BUILT: Mutex<Option<HashMap<String, PathBuf>>> = Mutex::new(None);

    // If a build has failed, the next test shows that too.
    let mut built = BUILT.lock().unwrap_or_else(PoisonError::into_inner);
    let built = built.get_or_insert_default();
    let library = built.entry(name.to_owned());
    library.or_insert_with(build).clone()
}

fn build_example(example: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = ["--package", "neoc-module", "--example", example];
    build(folder, &target, example)
}

/// As a crate of its own, because an example of a package cannot be in its tests. It has the same versions of all dependencies as neoc.
fn build_cellar() -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cellar");
    let neoc_module = Path::new(WORKSPACE).join("crates/neoc-module");
    // Rust shows a text as TOML reads it.
    let manifest = format!(
        "[package]\nname = \"cellar\"\nversion = \"0.0.1\"\nedition = \"2024\"\n\n\
         [lib]\npath = \"cellar.rs\"\ncrate-type = [\"cdylib\"]\n\n\
         [dependencies]\nneoc-module = {{ path = {:?} }}\n\n[workspace]\n",
        neoc_module.to_str().unwrap()
    );
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Cargo.toml"), manifest).unwrap();
    fs::write(folder.join("cellar.rs"), include_str!("cellar.rs")).unwrap();
    let lock = Path::new(WORKSPACE).join("Cargo.lock");
    fs::copy(lock, folder.join("Cargo.lock")).unwrap();
    build(&folder, &[], "cellar")
}

/// Returns where Cargo says that the library is, which depends on its settings.
fn build(folder: &Path, target: &[&str], name: &str) -> PathBuf {
    let output = Command::new(env!("CARGO"))
        .arg("build")
        .args(target)
        .arg("--message-format=json-render-diagnostics")
        .args(["--target-dir", TARGET])
        .current_dir(folder)
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    assert!(output.status.success(), "the library did not build");
    let messages = serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Value>();
    let mut files = messages
        .map(Result::unwrap)
        .filter(|message| message["target"]["name"] == name)
        .filter_map(|message| message["filenames"][0].as_str().map(PathBuf::from));
    files.next().expect("Cargo names the library")
}
