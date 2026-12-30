//! The examples of `neoc-module`, as packages of a project.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
};

use serde_json::Value;

/// Makes the folder the package of this example, with its library and the Luau files that are beside it.
pub fn write_package(folder: &Path, example: &str) {
    let [init, types] = match example {
        "ledger" => [
            include_str!("../../../neoc-module/examples/ledger.luau"),
            include_str!("../../../neoc-module/examples/ledger-native.luau"),
        ],
        "nursery" => [
            include_str!("../../../neoc-module/examples/nursery.luau"),
            include_str!("../../../neoc-module/examples/nursery-native.luau"),
        ],
        "sluice" => [
            include_str!("../../../neoc-module/examples/sluice.luau"),
            include_str!("../../../neoc-module/examples/sluice-native.luau"),
        ],
        _ => panic!("no Luau files are known for {example}"),
    };
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("init.luau"), init).unwrap();
    fs::write(folder.join("native.luau"), types).unwrap();
    fs::copy(library(example), folder.join(neoc_module::files::library())).unwrap();
}

/// Where the library of the example is, which is built once.
fn library(example: &str) -> PathBuf {
    static BUILT: Mutex<Option<HashMap<String, PathBuf>>> = Mutex::new(None);

    // If a build has failed, the next test shows that too.
    let mut built = BUILT.lock().unwrap_or_else(PoisonError::into_inner);
    let built = built.get_or_insert_default();
    let library = built.entry(example.to_owned());
    library.or_insert_with(|| build(example)).clone()
}

/// Returns where Cargo says that it is, which depends on its settings.
fn build(example: &str) -> PathBuf {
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
