//! Compares the generated files in the repository with what the bindgen makes now. After a change that is meant,
//! `ACCEPT=1` writes the new ones.
//!
//! The files are for every system that `neoc` runs on, and this test makes them on any of these systems. rustc
//! needs no other system for that, only its std.

#![feature(rustc_private)]
extern crate rustc_driver;

#[path = "common/files.rs"]
mod files;

use std::{
    env,
    io::BufRead,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::LazyLock,
    thread,
};

use module_bindgen::plan::Plan;
use serde_json::Value;

use files::check_file;

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// Those of `rust-toolchain.toml`. A test compares the two.
const SYSTEMS: [&str; 6] = [
    "aarch64-apple-darwin",
    "aarch64-pc-windows-msvc",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
];
/// The crates that the bindings use.
const CRATES: [&str; 2] = ["luau-vm", "lute"];

/// The files that cargo has built for all systems. Only they say where cargo puts them.
static LIBRARIES: LazyLock<Vec<PathBuf>> = LazyLock::new(|| {
    let mut build = Command::new(env::var_os("CARGO").unwrap());
    build.args([
        "build",
        "--locked",
        "--message-format=json-render-diagnostics",
    ]);
    build.args([
        "--target-dir",
        concat!(env!("CARGO_TARGET_TMPDIR"), "/systems"),
    ]);
    build.args(CRATES.map(|name| format!("--package={name}")));
    for system in SYSTEMS {
        build.args(["--target", system]);
        // This takes the place of the build script of `luau-sys`, which needs a C++ compiler for the system.
        // Without Luau, the crates only cannot be linked to a program.
        build.args([
            "--config",
            &format!("target.{system}.luau.rustc-link-lib=[]"),
        ]);
    }
    let build = build.current_dir(REPOSITORY).stderr(Stdio::inherit());
    let output = build.output().unwrap();
    assert!(output.status.success(), "{build:?} failed");
    let messages = output.stdout.lines();
    let messages = messages.map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap());
    let files = messages.flat_map(|message| match &message["filenames"] {
        Value::Array(files) => files.clone(),
        _ => Vec::new(),
    });
    files.map(|file| file.as_str().unwrap().into()).collect()
});

#[test]
fn std_is_up_to_date() {
    let plan = plan_for_all_systems("std");
    let folder = Path::new(REPOSITORY).join("crates/rust-std/generated");
    check_file(&folder.join("bindings.rs"), &plan.bindings());
    check_file(&folder.join("std.luau"), &plan.luau_types());
    check_file(&folder.join("report.md"), &plan.to_string());
}

#[test]
fn the_toolchain_has_the_same_systems() {
    let toolchain = include_str!("../../../rust-toolchain.toml");
    let (_, targets) = toolchain.split_once("targets = [").unwrap();
    let (targets, _) = targets.split_once(']').unwrap();
    // Every second part is between quotation marks.
    let targets: Vec<_> = targets.split('"').skip(1).step_by(2).collect();
    assert_eq!(targets, SYSTEMS);
}

#[test]
fn lute_is_up_to_date() {
    let plan = plan_for_all_systems("lute");
    let file = Path::new(REPOSITORY).join("crates/neoc-cli/src/lute.rs");
    check_file(&file, &plan.bindings());
}

fn plan_for_all_systems(crate_name: &str) -> Plan {
    let plans = thread::scope(|scope| {
        let plans = SYSTEMS.map(|system| scope.spawn(move || plan(crate_name, system)));
        plans.map(|plan| plan.join().unwrap())
    });
    Plan::merge(plans).unwrap()
}

fn plan(crate_name: &str, system: &str) -> Plan {
    let is_for_system = |file: &&PathBuf| file.iter().any(|folder| folder == system);
    let libraries = LIBRARIES.iter().filter(is_for_system);
    let mut arguments = vec![format!("--target={system}")];
    for library in libraries {
        let folder = library.parent().unwrap().display();
        arguments.push(format!("-Ldependency={folder}"));
        for name in CRATES.map(|name| name.replace('-', "_")) {
            if library.ends_with(format!("lib{name}.rlib")) {
                arguments.push(format!("--extern={name}={}", library.display()));
            }
        }
    }
    module_bindgen::plan(crate_name, &arguments).unwrap()
}
