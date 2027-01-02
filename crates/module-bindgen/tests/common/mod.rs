//! What the tests of the programs have in common: compiled crates, and a way to run the driver.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::LazyLock,
};

// The one of the library, or only its file where a test does not link rustc.
use super::cargo;

/// A package that uses `luau-vm`.
const NEOC_CLI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../neoc-cli");

/// The arguments with which rustc finds `luau-vm`. The first one who asks has cargo build it.
pub static LUAU_VM: LazyLock<Vec<String>> = LazyLock::new(|| {
    cargo::build(Path::new(NEOC_CLI), cargo::SYSTEM, false)
        .unwrap()
        .rustc_arguments
});

/// The folder of the rustc that cargo takes, with its programs in `bin`.
pub static SYSROOT: LazyLock<PathBuf> = LazyLock::new(|| {
    let sysroot = cargo::ask_rustc(Path::new(NEOC_CLI), "--print=sysroot");
    sysroot.unwrap().into()
});

pub fn rustc() -> Command {
    Command::new(SYSROOT.join("bin/rustc"))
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
    let mut driver = driver();
    driver.arg(crate_name).args(arguments).output().unwrap()
}

/// Asks the driver for the Luau types of a crate.
pub fn ask_for_types(crate_name: &str, arguments: &[String]) -> Output {
    let mut driver = driver();
    driver.args(["--types", crate_name]).args(arguments);
    driver.output().unwrap()
}

fn driver() -> Command {
    Command::new(env!("CARGO_BIN_EXE_module-bindgen-driver"))
}

/// Puts the Luau types of a crate into a folder, where scripts find them as they find the module.
pub fn install_types(folder: &Path, crate_name: &str, types: &[u8]) {
    let aliases = r#"{ "aliases": { "rust": "./rust" } }"#;
    fs::write(folder.join(".luaurc"), aliases).unwrap();
    let types_folder = folder.join("rust");
    fs::create_dir_all(&types_folder).unwrap();
    fs::write(types_folder.join(format!("{crate_name}.luau")), types).unwrap();
}

/// Runs Luau's type checker in a folder. The arguments are its options and a script.
pub fn check_types(folder: &Path, arguments: &[&str]) -> Output {
    let mut checker = Command::new(env::var_os("CARGO").unwrap());
    checker
        .args(["run", "--quiet", "--locked", "--package=luau-analyze"])
        .arg("--manifest-path")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"))
        .arg("--")
        .args(arguments)
        .current_dir(folder);
    checker.output().unwrap()
}

fn run(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?} failed");
}
