//! What the programs of this crate link, and that they work. A host can leave out what it does not offer to native modules.

#![cfg(target_os = "linux")]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::OnceLock,
};

use serde_json::Value;

const MINIMAL: &str = env!("CARGO_BIN_EXE_minimal-host");
const TASKS: &str = env!("CARGO_BIN_EXE_tasks-host");
const FULL: &str = env!("CARGO_BIN_EXE_full-host");

/// Parts of the names of symbols. Those of Rust are in the old and the new way to mangle.
const LEFT_OUT: [&str; 5] = [
    // The type checker.
    "lute_type_of_module",
    "_ZN4Luau11TypeChecker",
    "_ZN4Luau19ConstraintGenerator",
    "7luau_vm4luau13typeof_module",
    // Other VMs.
    "7luau_vm5child6create",
];

/// The names of the symbols of a 64-bit little-endian ELF file, one after the other. Not the whole file: the debug information also names
/// functions that the linker has dropped.
fn symbol_names(program: &str) -> Vec<u8> {
    const SYMBOL_TABLE: usize = 2;
    let file = fs::read(program).unwrap();
    assert!(file.starts_with(b"\x7fELF\x02\x01"));
    let number = |at: usize, size: usize| {
        let mut bytes = [0; 8];
        bytes[..size].copy_from_slice(&file[at..at + size]);
        u64::from_le_bytes(bytes) as usize
    };
    let section = |index: usize| number(0x28, 8) + index * number(0x3a, 2);
    let table = (0..number(0x3c, 2))
        .map(section)
        .find(|header| number(header + 4, 4) == SYMBOL_TABLE)
        .expect("the program is not stripped");
    let names = section(number(table + 40, 4));
    let start = number(names + 24, 8);
    file[start..start + number(names + 32, 8)].to_vec()
}

fn has(names: &[u8], part: &str) -> bool {
    names
        .windows(part.len())
        .any(|window| window == part.as_bytes())
}

#[test]
fn a_host_links_only_what_it_offers() {
    let [minimal, tasks, full] = [MINIMAL, TASKS, FULL].map(symbol_names);
    for part in LEFT_OUT {
        assert!(has(&full, part), "full-host has no {part}");
        assert!(!has(&minimal, part), "minimal-host has {part}");
        assert!(!has(&tasks, part), "tasks-host has {part}");
    }
}

/// Runs `main.luau` with this content, in a folder that also has the example `nursery` of `neoc-module` as a native module.
fn run(program: &str, script: &str) -> Output {
    run_with(program, "nursery", &[], script, None)
}

/// With this example as the native module, in a folder of its name, and these arguments behind `main.luau`. With a manifest beside
/// `native.luau`, the library is one that cannot be opened.
fn run_with(
    program: &str,
    example: &str,
    arguments: &[&str],
    script: &str,
    manifest: Option<&str>,
) -> Output {
    let folder = tempfile::tempdir().unwrap();
    let module = folder.path().join(example);
    fs::create_dir(&module).unwrap();
    // The library takes the place of this file.
    fs::write(module.join("native.luau"), "").unwrap();
    match manifest {
        Some(manifest) => {
            fs::write(module.join("loom.config.luau"), manifest).unwrap();
            fs::write(module.join("native.so"), "damaged").unwrap();
        }
        None => _ = fs::copy(library(example), module.join("native.so")).unwrap(),
    }
    fs::write(folder.path().join("main.luau"), script).unwrap();
    Command::new(program)
        .arg("main.luau")
        .args(arguments)
        .env("NEOC_ALLOW", example)
        .current_dir(folder.path())
        .output()
        .unwrap()
}

/// Builds the libraries and returns where Cargo says that this one is, which depends on its settings.
fn library(example: &str) -> &'static Path {
    static LIBRARIES: OnceLock<Vec<(String, PathBuf)>> = OnceLock::new();
    let libraries = LIBRARIES.get_or_init(|| {
        let output = Command::new(env!("CARGO"))
            .args(["build", "--package", "neoc-module"])
            .args(["--example", "nursery", "--example", "satchel"])
            .arg("--message-format=json-render-diagnostics")
            .args(["--target-dir", concat!(env!("CARGO_TARGET_TMPDIR"), "/..")])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        assert!(output.status.success(), "the libraries did not build");
        let messages = serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Value>();
        messages
            .map(Result::unwrap)
            .filter_map(|message| {
                let name = message["target"]["name"].as_str()?.to_owned();
                Some((name, message["filenames"][0].as_str()?.into()))
            })
            .collect()
    });
    let found = libraries.iter().find(|(name, _)| name == example);
    &found.expect("Cargo names the library").1
}

#[test]
fn each_host_runs_a_script() {
    for program in [MINIMAL, TASKS, FULL] {
        let output = run(program, "print(1 + 1)");
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"2\n");
    }
}

#[test]
fn only_a_host_that_offers_what_a_native_module_wants_loads_it() {
    let script = "local native = require('./nursery/native') native.neoc.wait(0) print(type(native.neoc.type_of_module))";
    let output = run(FULL, script);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"function\n");
    for (program, missing) in [(MINIMAL, "spawn"), (TASKS, "create_vm")] {
        let output = run(program, script);
        let error = String::from_utf8_lossy(&output.stderr);
        let expected = format!("'{missing}' is not offered by this program");
        assert!(
            !output.status.success() && error.contains(&expected),
            "{output:?}"
        );
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn a_host_refuses_what_it_does_not_offer_before_it_opens_the_library() {
    let manifest = r#"return { native = { needs = { "create_vm", "wait" } } }"#;
    let script = "require('./nursery/native')";
    for (program, missing) in [
        (MINIMAL, "`create_vm`, `wait`"),
        (TASKS, "`create_vm`"),
        (FULL, ""),
    ] {
        let output = run_with(program, "nursery", &[], script, Some(manifest));
        assert!(!output.status.success(), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("could not load the native module"),
            "{error}"
        );
        let refusal = format!("it needs what is not offered by this program: {missing}");
        // What `full-host` offers is all of it, so it tries to open the library.
        assert_eq!(error.contains("it needs"), !missing.is_empty(), "{error}");
        assert!(missing.is_empty() || error.contains(&refusal), "{error}");
    }
}

#[test]
fn a_host_gives_a_native_module_the_arguments_of_the_script() {
    let script = "print(table.unpack(require('./satchel/native').script_arguments()))";
    let output = run_with(FULL, "satchel", &["one", "two"], script, None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"main.luau\tone\ttwo\n");
    let manifest = r#"return { native = { needs = { "script_arguments" } } }"#;
    for program in [MINIMAL, TASKS] {
        for (manifest, expected) in [
            (None, "'script_arguments' is not offered by this program"),
            (
                Some(manifest),
                "it needs what is not offered by this program: `script_arguments`",
            ),
        ] {
            let output = run_with(program, "satchel", &["one"], script, manifest);
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success() && error.contains(expected),
                "{output:?}"
            );
            assert!(output.stdout.is_empty());
        }
    }
}
