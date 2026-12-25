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
/// The crates that the bindings use.
const CRATES: [&str; 2] = ["luau-vm", "lute"];

/// The files that cargo has built for all systems. Their paths come from cargo's messages in JSON: nothing else
/// says where it puts them.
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
    let encryption = encryption_library();
    for system in systems() {
        build.args(["--target", system]);
        // This takes the place of the build script of `luau-sys`, which needs a C++ compiler for the system.
        // Without Luau, the crates only cannot be linked to a program.
        build.args([
            "--config",
            &format!("target.{system}.luau.rustc-link-lib=[]"),
        ]);
        // The same for the C of `aws-lc-sys`, whose build script says which declarations fit, and where its headers are.
        build.args([
            "--config",
            &format!(
                "target.{system}.{encryption}.rustc-cfg=['{}']",
                system.replace('-', "_")
            ),
        ]);
        build.args([
            "--config",
            &format!("target.{system}.{encryption}.include=''"),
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

/// What `aws-lc-sys` calls its C library, which has the version in its name.
fn encryption_library() -> String {
    let lock_file = include_str!("../../../Cargo.lock");
    let (_, package) = lock_file.split_once("name = \"aws-lc-sys\"").unwrap();
    let version = package.split('"').nth(1).unwrap();
    format!("aws_lc_{}", version.replace('.', "_"))
}

/// Those that the toolchain has a std for.
fn systems() -> impl Iterator<Item = &'static str> {
    let toolchain = include_str!("../../../rust-toolchain.toml");
    let (_, targets) = toolchain.split_once("targets = [").unwrap();
    let (targets, _) = targets.split_once(']').unwrap();
    // Every second part is between quotation marks.
    targets.split('"').skip(1).step_by(2)
}

#[test]
fn lute_is_up_to_date() {
    let plan = plan_for_all_systems("lute");
    let file = Path::new(REPOSITORY).join("crates/neoc-cli/src/lute.rs");
    check_file(&file, &plan.bindings());
}

fn plan_for_all_systems(crate_name: &str) -> Plan {
    let plans = thread::scope(|scope| {
        let plans = systems().map(|system| scope.spawn(move || plan(crate_name, system)));
        // All must start before the first one ends.
        let plans: Vec<_> = plans.collect();
        let plans = plans.into_iter().map(|plan| plan.join().unwrap());
        plans.collect::<Vec<_>>()
    });
    Plan::merge(plans).unwrap()
}

fn plan(crate_name: &str, system: &str) -> Plan {
    // What it uses of macros is built for the system that runs rustc, and rustc looks for that too.
    let is_host_dynamic_library =
        |file: &PathBuf| file.extension() == Some(env::consts::DLL_EXTENSION.as_ref());
    let is_for_system = |file: &PathBuf| file.iter().any(|folder| folder == system);
    let libraries = LIBRARIES
        .iter()
        .filter(|&file| is_for_system(file) || is_host_dynamic_library(file));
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
