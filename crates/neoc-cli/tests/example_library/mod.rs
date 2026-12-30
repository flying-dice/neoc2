//! The examples of `neoc-module`, as packages of a project.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::Value;

/// Builds the example and returns where Cargo says that it is, which depends on its settings.
pub fn build(example: &str) -> PathBuf {
    let output = Command::new(env!("CARGO"))
        .args(["build", "--package", "neoc-module", "--example", example])
        .arg("--message-format=json-render-diagnostics")
        .args(["--target-dir", concat!(env!("CARGO_TARGET_TMPDIR"), "/..")])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    assert!(output.status.success(), "the library did not build");
    let messages = serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Value>();
    let mut files = messages
        .map(Result::unwrap)
        .filter(|message| message["target"]["name"] == example)
        .filter_map(|message| message["filenames"][0].as_str().map(PathBuf::from));
    files.next().expect("Cargo names the library")
}

/// Makes the folder a package with this library and these Luau files.
pub fn write_package(folder: &Path, library: &Path, init: &str, types: &str) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("init.luau"), init).unwrap();
    fs::write(folder.join("native.luau"), types).unwrap();
    fs::copy(library, folder.join(neoc_module::files::library())).unwrap();
}
