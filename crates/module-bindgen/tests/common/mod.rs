//! What the tests of the programs have in common: `luau-vm`, compiled crates, and a way to run the driver.

#[path = "../../src/cargo.rs"]
mod cargo;

use std::{
    path::Path,
    process::{Command, Output},
    sync::LazyLock,
};

/// A package that uses `luau-vm`.
const NEOC_CLI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../neoc-cli");

/// The arguments with which rustc finds `luau-vm`. The first one who asks has cargo build it.
pub static LUAU_VM: LazyLock<Vec<String>> =
    LazyLock::new(|| cargo::rustc_arguments(Path::new(NEOC_CLI)).unwrap());

/// Compiles a crate into the folder, where it also finds the crates that it uses. The edition is 2024 if the
/// arguments do not say otherwise.
pub fn compile(source: &Path, folder: &Path, arguments: &[String]) {
    let has_edition = arguments
        .iter()
        .any(|argument| argument.starts_with("--edition"));
    run(Command::new("rustc")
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
