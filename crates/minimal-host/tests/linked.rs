//! What the programs of this crate link, and that they work. A host can leave out what it does not offer to native modules.

#![cfg(target_os = "linux")]

use std::{
    collections::BTreeSet,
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
const LEFT_OUT: [&str; 11] = [
    // The type checker.
    "lute_type_of_module",
    "_ZN4Luau11TypeChecker",
    "_ZN4Luau19ConstraintGenerator",
    "7luau_vm4luau13typeof_module",
    // The trees of sources. Luau's own parser is in every host, because each compiles its scripts.
    "lute_parse",
    "lute_create_span",
    "12AstSerialize",
    "7luau_vm4luau5parse",
    // What schedules and is not in `NativeOffer::TASKS`.
    "7luau_vm5tasks6resume",
    "7luau_vm5tasks10defer_self",
    // Other VMs.
    "7luau_vm5child6create",
];

/// Crates of the libraries of Rust and Lute for scripts: those that `neoc` had, and some that are packages now. No program here may have
/// anything of them, `neoc` included.
const OF_LIBRARIES: [&str; 6] = [
    "rust-std",
    "std-fs",
    "std-process",
    "lute",
    "lute-library",
    "lute-fs",
];
/// What `neoc` has built in, and other hosts start as a program next to them.
const INSTALLER: &str = "neoc-install";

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

/// Whether a symbol is from this crate. Rust mangles the start of its path as `Cs`, a hash in letters and digits, `_`, and the length and
/// the name of the crate. The C++ functions whose names start with `lute_` do not look like that.
fn is_from(names: &[u8], name: &str) -> bool {
    let name = name.replace('-', "_");
    let start = format!("_{}{name}", name.len());
    let mut places = names.windows(start.len()).enumerate();
    places.any(|(place, window)| window == start.as_bytes() && ends_with_hash(&names[..place]))
}

fn ends_with_hash(before: &[u8]) -> bool {
    // With the letters before the `Cs`, which say what the path is of.
    let mut runs = before.rsplit(|byte| !byte.is_ascii_alphanumeric());
    runs.next().is_some_and(|run| has(run, "Cs"))
}

/// Builds the program or the example, and returns where Cargo says that it is, which depends on its settings.
fn built(package: &str, kind: &str, name: &str) -> PathBuf {
    let output = Command::new(env!("CARGO"))
        .args(["build", "--package", package, kind, name])
        .arg("--message-format=json-render-diagnostics")
        .args(["--target-dir", concat!(env!("CARGO_TARGET_TMPDIR"), "/..")])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    assert!(output.status.success(), "{name} did not build");
    let messages = serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Value>();
    let mut files = messages
        .map(Result::unwrap)
        .filter(|message| message["target"]["name"] == name)
        .filter_map(|message| message["filenames"][0].as_str().map(PathBuf::from));
    files.next().expect("Cargo names what it built")
}

#[test]
fn no_program_links_a_library_for_scripts() {
    let neoc = built("neoc-cli", "--bin", "neoc");
    let neoc = neoc.to_str().unwrap();
    for program in [neoc, MINIMAL, TASKS, FULL] {
        let names = symbol_names(program);
        // Also shows that the search finds a crate that is there.
        let has_installer = is_from(&names, INSTALLER);
        assert_eq!(has_installer, program == neoc, "{INSTALLER} in {program}");
        for name in OF_LIBRARIES {
            assert!(!is_from(&names, name), "{program} has {name}");
        }
    }
}

/// The names of the crates that the package is built from.
fn dependencies_of(package: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO"))
        .args(["tree", "--locked", "--package", package])
        .args(["--edges", "normal", "--prefix", "none", "--no-dedupe"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    assert!(output.status.success(), "cargo tree failed");
    let lines = String::from_utf8(output.stdout).unwrap();
    let names = lines.lines().filter_map(|line| line.split(' ').next());
    names.map(str::to_owned).collect()
}

#[test]
fn no_program_depends_on_a_library_for_scripts() {
    for (package, has_installer) in [
        ("neoc-cli", true),
        ("minimal-host", false),
        (INSTALLER, true),
    ] {
        let dependencies = dependencies_of(package);
        let found = dependencies.contains(INSTALLER);
        assert_eq!(found, has_installer, "{INSTALLER} in {package}");
        for name in OF_LIBRARIES.into_iter().chain(["sqlx-module"]) {
            assert!(!dependencies.contains(name), "{package} has {name}");
        }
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

/// Each hook is a symbol of its own, which only a library that has one exports.
#[test]
fn a_library_without_a_hook_exports_no_symbol_for_it() {
    let file = fs::read(library("nursery")).unwrap();
    assert!(has(&file, "neoc_module_v1"));
    assert!(!has(&file, "neoc_module_flush_v1"));
    assert!(!has(&file, "neoc_module_release_v1"));
}

/// Where the library of this example of `neoc-module` is.
fn library(example: &str) -> &'static Path {
    static LIBRARIES: OnceLock<[(&str, PathBuf); 2]> = OnceLock::new();
    let libraries = LIBRARIES.get_or_init(|| {
        ["nursery", "satchel"].map(|name| (name, built("neoc-module", "--example", name)))
    });
    let found = libraries.iter().find(|(name, _)| *name == example);
    &found.expect("it is one of these").1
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
    for (program, missing) in [(MINIMAL, "spawn"), (TASKS, "resume")] {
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
