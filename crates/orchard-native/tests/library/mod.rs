//! The native module of `orchard` as the tests load it: the library that cargo builds, in a folder as a package has it.

use std::{
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};

use tempfile::TempDir;

pub const TYPES: &str = include_str!("../../generated/native.luau");

/// The library that cargo builds of the generated source. A test does not have it built by itself.
pub static LIBRARY: LazyLock<PathBuf> = LazyLock::new(|| {
    // `target`, where cargo puts its `tmp`.
    let target = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args([
        "build",
        "--package",
        "orchard-native",
        "--target-dir",
        target,
    ]);
    let status = cargo.current_dir(env!("CARGO_MANIFEST_DIR")).status();
    assert!(status.unwrap().success(), "the library did not build");
    Path::new(target).join(format!("debug/{DLL_PREFIX}orchard_native{DLL_SUFFIX}"))
});

/// A folder with the native module as a package has it: `orchard/native`, with its types.
pub fn folder_with_module() -> TempDir {
    let folder = TempDir::new().unwrap();
    let package = folder.path().join("orchard");
    fs::create_dir(&package).unwrap();
    fs::write(package.join("native.luau"), TYPES).unwrap();
    fs::copy(&*LIBRARY, package.join(format!("native{DLL_SUFFIX}"))).unwrap();
    folder
}
