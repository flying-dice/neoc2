//! What the tests of installed packages share: they build the programs and libraries with the profile of the test, release packages on a
//! GitHub of their own, and run the programs that users run.

#[path = "../features/github.rs"]
#[allow(dead_code, reason = "the scenarios use all of it")]
pub mod github;

use std::{
    collections::BTreeMap,
    env::consts::{DLL_PREFIX, DLL_SUFFIX, EXE_SUFFIX},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use native_release::{THIS, asset, record, stage};
use tempfile::TempDir;

use github::GitHub;

/// `target`, where cargo puts its `tmp`.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");
pub const ORCHARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../orchard-native");
pub const TAG: &str = "v1.0.0";
/// What an installation takes from the archive of the repository.
const PACKAGE: [&str; 3] = ["init.luau", "native.luau", "loom.config.luau"];

/// Of the test, and so of all that it builds.
const PROFILE: &str = if cfg!(debug_assertions) {
    "debug"
} else {
    "release"
};

/// What tells cargo where to build, and with which profile.
fn build_settings() -> Vec<&'static str> {
    let mut settings = vec!["--target-dir", TARGET];
    if PROFILE == "release" {
        settings.push("--release");
    }
    settings
}

fn cargo_build(arguments: &[&str]) {
    let mut cargo = Command::new(env!("CARGO"));
    cargo.arg("build").args(arguments).args(build_settings());
    let status = cargo.current_dir(env!("CARGO_MANIFEST_DIR")).status();
    assert!(status.unwrap().success(), "{arguments:?} did not build");
}

/// Builds all programs of these members of the workspace.
pub fn build_programs(members: &[&str]) {
    let members = members.iter().flat_map(|&member| ["--package", member]);
    cargo_build(&members.chain(["--bins"]).collect::<Vec<_>>());
}

/// Builds the example of `neoc-module`, and returns its library.
pub fn example_library(name: &str) -> Vec<u8> {
    cargo_build(&["--package", "neoc-module", "--example", name]);
    let library = format!("{PROFILE}/examples/{DLL_PREFIX}{name}{DLL_SUFFIX}");
    fs::read(Path::new(TARGET).join(library)).unwrap()
}

/// Only has this system.
pub fn stage_of_this_build(package: &Path, folder: &Path, source: &str) -> PathBuf {
    let assets = folder.join("assets");
    record(package, source, &assets, &build_settings()).unwrap();
    let release = folder.join("release");
    stage(package, &assets, source, &release, true).unwrap();
    release
}

/// Releases what is staged in this folder.
pub fn serve_release(github: &GitHub, repository: &str, release: &Path) {
    let files = PACKAGE.map(|name| {
        let text = fs::read_to_string(release.join(name)).unwrap();
        (name.to_owned(), text)
    });
    github.release(repository, TAG, &files);
    for entry in fs::read_dir(release).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let content = fs::read(entry.path()).unwrap();
        github.serve(&asset_path(repository, &name), content);
    }
}

/// Releases a package with these files and this library. Its manifest names it like the repository, and has `needs` in the table
/// `native`, which can be empty.
pub fn release_library(
    github: &GitHub,
    repository: &str,
    files: &[(&str, &str)],
    library: Vec<u8>,
    needs: &str,
) {
    let name = repository.rsplit('/').next().unwrap();
    let manifest = format!(
        "return {{ package = {{ name = \"{name}\" }}, native = {{ systems = {{ \"{THIS}\" }}, {needs} }} }}"
    );
    let files = files.iter().copied();
    let files = files.chain([("loom.config.luau", manifest.as_str())]);
    let files = files.map(|(name, text)| (name.to_owned(), text.to_owned()));
    github.release(repository, TAG, &files.collect::<Vec<_>>());
    github.add_assets(repository, TAG, &[(asset(THIS), library)], <[u8]>::to_vec);
}

pub const HIVE_NEEDS: &str = r#"needs = { "defer", "objects", "optional_objects", "spawn" }"#;
pub const HIVE_LUAU: &str = include_str!("../../../neoc-module/examples/hive.luau");
pub const HIVE_TYPES: &str = include_str!("../../../neoc-module/examples/hive-native.luau");

pub fn asset_path(repository: &str, name: &str) -> String {
    format!("/{repository}/releases/download/{TAG}/{name}")
}

pub fn program_path(name: &str) -> PathBuf {
    Path::new(TARGET).join(format!("{PROFILE}/{name}{EXE_SUFFIX}"))
}

pub fn program(name: &str, project: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(program_path(name));
    command.args(arguments).current_dir(project);
    command
}

/// An empty one.
pub fn project() -> TempDir {
    let project = TempDir::new().unwrap();
    // Or else `neoc` could take a project around the folder for this one.
    let manifest = "return { package = { name = \"app\" } }\n";
    fs::write(project.path().join("loom.config.luau"), manifest).unwrap();
    project
}

/// What somebody else gets of the project before installing its packages.
pub fn locked_copy(project: &Path) -> TempDir {
    let copy = TempDir::new().unwrap();
    for file in ["loom.config.luau", "neoc.lock", ".luaurc"] {
        fs::copy(project.join(file), copy.path().join(file)).unwrap();
    }
    copy
}

/// All files and folders, with the contents of the files.
pub fn files_in(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_in(&path));
            files.insert(path, Vec::new());
        } else {
            let content = fs::read(&path).unwrap();
            files.insert(path, content);
        }
    }
    files
}
