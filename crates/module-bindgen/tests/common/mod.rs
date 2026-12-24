//! What the tests of the programs have in common: packages, compiled crates, and a way to run the driver.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::LazyLock,
};

use tempfile::TempDir;

// The one of the library, or only its file where a test does not link rustc.
use super::cargo;

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// All packages are built here, so that cargo builds Luau only once.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/packages");

/// The arguments with which rustc finds `luau-vm`. The first one who asks has cargo build it. Each process
/// has a package of its own. It stays, because a relative `CARGO_TARGET_DIR` has cargo build inside it.
pub static LUAU_VM: LazyLock<Vec<String>> = LazyLock::new(|| {
    let package = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).unwrap().keep();
    write_package(&package, "");
    cargo::rustc_arguments(&package).unwrap()
});

/// A package that uses `luau-vm`, and what these lines name.
pub fn write_package(folder: &Path, dependencies: &str) {
    let luau_vm = format!("{REPOSITORY}/crates/luau-vm");
    let manifest = format!(
        "[workspace]\n{}[dependencies]\nluau-vm = {{ path = {luau_vm:?} }}\n{dependencies}\n",
        manifest("uses")
    );
    write(&folder.join("Cargo.toml"), &manifest);
    write(&folder.join("src/lib.rs"), "");
    // With the same versions, cargo has nothing to download.
    let versions = fs::read_to_string(format!("{REPOSITORY}/Cargo.lock")).unwrap();
    write(&folder.join("Cargo.lock"), &versions);
    let settings = format!("[net]\noffline = true\n[build]\ntarget-dir = {TARGET:?}\n");
    write(&folder.join(".cargo/config.toml"), &settings);
}

/// Other tables can follow.
pub fn manifest(name: &str) -> String {
    format!("[package]\nname = '{name}'\nversion = '0.1.0'\nedition = '2024'\n")
}

pub fn write(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

/// The one that cargo takes too.
pub fn rustc() -> Command {
    Command::new(env::var_os("RUSTC").unwrap_or("rustc".into()))
}

/// The folder of rustc, with its programs in `bin`.
pub fn sysroot() -> PathBuf {
    let output = rustc().arg("--print=sysroot").output().unwrap();
    str::from_utf8(&output.stdout).unwrap().trim().into()
}

/// Compiles a crate into the folder, where it also finds the crates that it uses. The edition is 2024 if the
/// arguments do not say otherwise.
pub fn compile(source: &Path, folder: &Path, arguments: &[String]) {
    let has_edition = arguments
        .iter()
        .any(|argument| argument.starts_with("--edition"));
    run(rustc()
        .args(["--crate-type=lib", "--cap-lints=allow"])
        .args((!has_edition).then_some("--edition=2024"))
        .arg(source)
        .arg("-L")
        .arg(folder)
        .arg("--out-dir")
        .arg(folder)
        .args(arguments)
        .env("RUSTC_BOOTSTRAP", "1"));
}

/// Asks the driver for the report of a crate.
pub fn ask(crate_name: &str, arguments: &[String]) -> Output {
    let mut program = Command::new(env!("CARGO_BIN_EXE_module-bindgen-driver"));
    program.arg(crate_name).args(arguments).output().unwrap()
}

fn run(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?} failed");
}
