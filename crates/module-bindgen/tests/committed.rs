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

use module_bindgen::{NativePlan, plan::Plan};
use serde_json::Value;

use files::check_file;

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// The crates that the bindings and the native modules use, and those that are planned.
const CRATES: [&str; 4] = ["luau-vm", "lute", "neoc-module", "orchard"];

/// What the build script of `openssl-sys` says of the version in `Cargo.lock`. If it has changed, take these from its
/// output, in cargo's folder.
const OPENSSL: [(&str, &str); 4] = [
    ("version_number", "'40100000'"),
    ("include", "'/usr/include'"),
    (
        "conf",
        "'OPENSSL_NO_IDEA,OPENSSL_NO_CAMELLIA,OPENSSL_NO_COMP,OPENSSL_NO_ENGINE,OPENSSL_NO_SEED'",
    ),
    (
        "rustc-cfg",
        r#"['osslconf="OPENSSL_NO_IDEA"', 'osslconf="OPENSSL_NO_CAMELLIA"', 'osslconf="OPENSSL_NO_COMP"',
        'osslconf="OPENSSL_NO_ENGINE"', 'osslconf="OPENSSL_NO_SEED"', 'openssl', 'ossl101', 'ossl102', 'ossl102f',
        'ossl102h', 'ossl110', 'ossl110f', 'ossl110g', 'ossl110h', 'ossl111', 'ossl111b', 'ossl111c', 'ossl111d',
        'ossl300', 'ossl320', 'ossl330', 'ossl340', 'ossl350', 'ossl400', 'ossl410']"#,
    ),
];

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
    for system in systems() {
        build.args(["--target", system]);
        // These take the place of build scripts that need a C compiler for the system. Without the libraries, the crates
        // only cannot be linked to a program.
        for library in ["luau", "curl", "openssl", "z"] {
            build.args([
                "--config",
                &format!("target.{system}.{library}.rustc-link-lib=[]"),
            ]);
        }
        for (setting, value) in OPENSSL {
            build.args([
                "--config",
                &format!("target.{system}.openssl.{setting}={value}"),
            ]);
        }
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
    let (plan, native) = plan_for_all_systems("std");
    let folder = Path::new(REPOSITORY).join("crates/rust-std/generated");
    check_file(&folder.join("bindings.rs"), &plan.bindings());
    check_file(&folder.join("std.luau"), &plan.luau_types());
    check_file(&folder.join("report.md"), &plan.to_string());
    check_file(&folder.join("native-gaps.md"), &native.gaps());
}

#[test]
fn orchard_is_up_to_date() {
    let (plan, native) = plan_for_all_systems("orchard");
    for system in systems() {
        native.build_source(&arguments_for(system)).unwrap();
    }
    let folder = Path::new(REPOSITORY).join("crates/orchard-native/generated");
    check_file(&folder.join("bindings.rs"), &plan.bindings());
    for (name, text) in native.files() {
        check_file(&folder.join(name), &text);
    }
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
    let (plan, native) = plan_for_all_systems("lute");
    let folder = Path::new(REPOSITORY).join("crates/lute-library");
    check_file(&folder.join("src/lute.rs"), &plan.bindings());
    check_file(&folder.join("native-gaps.md"), &native.gaps());
}

fn plan_for_all_systems(crate_name: &str) -> (Plan, NativePlan) {
    let systems: Vec<_> = systems().collect();
    // rustc needs hundreds of MB for each system, and CI limits the memory of a process.
    let plans = systems.chunks(2).flat_map(|systems| {
        thread::scope(|scope| {
            let plans = systems.iter();
            let plans = plans.map(|system| scope.spawn(move || plan(crate_name, system)));
            // All must start before the first one ends.
            let plans: Vec<_> = plans.collect();
            let plans = plans.into_iter().map(|plan| plan.join().unwrap());
            plans.collect::<Vec<_>>()
        })
    });
    let (plans, natives): (Vec<_>, Vec<_>) = plans.unzip();
    (
        Plan::merge(plans).unwrap(),
        NativePlan::merge(natives).unwrap(),
    )
}

fn plan(crate_name: &str, system: &str) -> (Plan, NativePlan) {
    module_bindgen::plan_with_native(crate_name, &arguments_for(system)).unwrap()
}

/// For rustc, to find the crates for this system.
fn arguments_for(system: &str) -> Vec<String> {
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
    arguments
}
