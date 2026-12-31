//! Compares the generated files in the repository with what the bindgen makes now. After a change that is meant,
//! `ACCEPT=1` writes the new ones. Those of std are not here, but in the `neoc-std` repository: this test only makes them in
//! memory, as those of a large crate that differs between the systems.
//!
//! The files are for every system that `neoc` runs on, and this test makes them on any of these systems. rustc
//! needs no other system for that, only its std.

#![feature(rustc_private)]
extern crate rustc_driver;

#[path = "common/files.rs"]
mod files;

use std::{
    collections::BTreeSet,
    env,
    io::BufRead,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::LazyLock,
    thread,
};

use module_bindgen::{
    LeftOut, NativePlan, SystemPlan, cargo,
    plan::{Answer, Offer, Plan},
};
use serde_json::Value;

use files::check_file;

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// The crates that the bindings and the native modules use, and those that are planned.
const CRATES: [&str; 3] = ["luau-vm", "neoc-module", "orchard"];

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
    // For the `async` functions of the crates in native modules.
    build.arg("--features=neoc-module/async");
    for system in systems() {
        build.args(["--target", system]);
        // This takes the place of a build script that needs a C++ compiler for the system. Without the library, the crates
        // only cannot be linked to a program.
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
fn a_native_module_of_std_has_all_that_its_bindings_have() {
    let (plan, natives) = plan_for_all_systems("std");
    let native = NativePlan::merge(natives, &LeftOut::default()).unwrap();
    let gaps = native.gaps();
    // The list behind the counts has a line for each signature.
    let missing: Vec<_> = gaps.lines().filter(|line| line.starts_with("- ")).collect();
    assert!(missing.is_empty(), "{}", missing.join("\n"));
    build_for_all_systems(&native);

    let bindings = plan.bindings();
    let [(_, source), (_, types), _] = native.files();
    for (path, systems) in [
        (
            "std::fs::read_to_string",
            &["linux", "macos", "windows"][..],
        ),
        ("std::os::unix::fs::chown", &["linux", "macos"]),
        ("std::os::windows::fs::symlink_file", &["windows"]),
    ] {
        assert_eq!(offered_on(&plan, path), systems, "{path}");
        let call = format!("::{path}(");
        assert!(bindings.contains(&call), "the bindings lack {path}");
        assert!(source.contains(&call), "the native module lacks {path}");
        let name = path.rsplit("::").next().unwrap();
        assert!(types.contains(&format!("{name}: (")), "no type for {path}");
    }
}

/// The systems on which scripts can call the function.
fn offered_on(plan: &Plan, path: &str) -> Vec<String> {
    let is_offer = |answer: &Answer| matches!(answer, Answer::Offered(Offer::Function(_)));
    let items = plan.items.iter();
    let offers = items.filter(|item| item.path == path && is_offer(&item.answer));
    let names: BTreeSet<_> = offers
        .flat_map(|item| &item.systems)
        .map(|system| system.os.clone())
        .collect();
    names.into_iter().collect()
}

#[test]
fn orchard_is_up_to_date() {
    let (plan, natives) = plan_for_all_systems("orchard");
    let native = NativePlan::merge(natives.clone(), &LeftOut::default()).unwrap();
    let folder = Path::new(REPOSITORY).join("crates/orchard-native/generated");
    check_file(&folder.join("bindings.rs"), &plan.bindings());
    check_native_module("orchard-native", &native);

    // Here and not in a test of its own, which would plan the same crate again.
    let package = Path::new(REPOSITORY).join("crates/orchard-picked-native");
    let left_out = LeftOut::from_metadata(&cargo::left_out(&package).unwrap()).unwrap();
    let native = NativePlan::merge(natives, &left_out).unwrap();
    check_native_module("orchard-picked-native", &native);
}

fn check_native_module(package: &str, native: &NativePlan) {
    build_for_all_systems(native);
    let folder = Path::new(REPOSITORY)
        .join("crates")
        .join(package)
        .join("generated");
    for (name, text) in native.files() {
        check_file(&folder.join(name), &text);
    }
}

fn build_for_all_systems(native: &NativePlan) {
    for system in systems() {
        native.build_source(&arguments_for(system)).unwrap();
    }
}

/// Or else a release of it would leave out a system, or promise one that nothing is built for.
#[test]
fn the_packages_of_orchard_are_for_every_system() {
    let manifests = [
        (
            "orchard-native",
            include_str!("../../orchard-native/loom.config.luau"),
        ),
        (
            "orchard-picked-native",
            include_str!("../../orchard-picked-native/loom.config.luau"),
        ),
    ];
    for (package, manifest) in manifests {
        let (_, list) = manifest.split_once("systems = {").unwrap();
        let (list, _) = list.split_once('}').unwrap();
        let advertised: BTreeSet<_> = list.split('"').skip(1).step_by(2).collect();
        let systems: BTreeSet<_> = systems().collect();
        let missing: Vec<_> = systems.difference(&advertised).collect();
        let extra: Vec<_> = advertised.difference(&systems).collect();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "crates/{package}/loom.config.luau lacks {missing:?}, and has {extra:?} beyond rust-toolchain.toml"
        );
    }
}

/// So one native module cannot be generated for both: a plan is about an OS and a processor, and `Plan::merge` refuses
/// two plans for one pair, which its tests show. rustc says this without a std for musl.
#[test]
fn gnu_and_musl_are_one_system_to_a_plan() {
    let cfg = |system: &str| {
        let mut rustc = Command::new("rustc");
        rustc.args(["--print=cfg", "--target", system]);
        let output = rustc.current_dir(REPOSITORY).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let [gnu, musl] = ["x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl"].map(cfg);
    let of_a_plan = |cfg: &str| {
        let lines = cfg
            .lines()
            .filter(|line| line.starts_with("target_os=") || line.starts_with("target_arch="));
        lines.map(str::to_owned).collect::<Vec<_>>()
    };
    assert_eq!(of_a_plan(&gnu), of_a_plan(&musl));
    assert_ne!(gnu, musl);
}

/// Those that the toolchain has a std for.
fn systems() -> impl Iterator<Item = &'static str> {
    let toolchain = include_str!("../../../rust-toolchain.toml");
    let (_, targets) = toolchain.split_once("targets = [").unwrap();
    let (targets, _) = targets.split_once(']').unwrap();
    // Every second part is between quotation marks.
    targets.split('"').skip(1).step_by(2)
}

fn plan_for_all_systems(crate_name: &str) -> (Plan, Vec<SystemPlan>) {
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
    (Plan::merge(plans).unwrap(), natives)
}

fn plan(crate_name: &str, system: &str) -> (Plan, SystemPlan) {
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
