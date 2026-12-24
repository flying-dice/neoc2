//! What the tests of the program have in common: `luau-vm`, compiled crates, and a way to run it.

use std::{
    env, fs,
    path::Path,
    process::{Command, Output},
    sync::LazyLock,
};

/// `target`, where cargo puts its `tmp`.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");

/// The arguments with which rustc finds `luau-vm`. The first one who asks has cargo build it.
pub static LUAU_VM: LazyLock<Vec<String>> = LazyLock::new(|| {
    run(Command::new(env!("CARGO"))
        .args(["build", "--package", "luau-vm", "--target-dir", TARGET])
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    let built = Path::new(TARGET).join("debug");
    let library = built.join("libluau_vm.rlib");
    let mut arguments = vec![format!("--extern=luau_vm={}", library.display())];
    let luau = fs::read_dir(built.join("build/luau-sys")).unwrap();
    let folders = luau.map(|folder| folder.unwrap().path().join("out"));
    arguments.extend(folders.map(|folder| format!("-L{}", folder.display())));
    arguments
});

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

/// Asks for the report of a crate, as a developer would.
pub fn ask(crate_name: &str, arguments: &[String]) -> Output {
    let mut program = Command::new(env!("CARGO_BIN_EXE_module-bindgen"));
    program.arg(crate_name).args(arguments).output().unwrap()
}

fn run(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?} failed");
}
