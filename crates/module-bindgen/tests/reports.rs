//! Compares whole reports with the expected ones. After a change that is meant, `ACCEPT=1` writes the new
//! ones, and the difference shows what it does.

#![feature(rustc_private)]
extern crate rustc_driver;

mod common;

use std::{collections::BTreeMap, env, fs, path::Path, process::Command};

use module_bindgen::{
    cargo,
    plan::{Answer, Binding, Offer},
};
use tempfile::TempDir;

use common::{LUAU_VM, SYSROOT, ask, compile};

const SAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sample");

#[test]
fn paths() {
    check_sample("paths");
}

#[test]
fn signatures() {
    check_sample("signatures");
}

#[test]
fn hostile() {
    check_sample("hostile");
}

/// Each function that std offers outside `os` and `arch`, with its signatures, so that none is lost.
#[test]
fn std_offers() {
    let report = report("std", &LUAU_VM);
    // Each system and each processor has its own functions there.
    let is_everywhere =
        |line: &&str| !line.contains("`std::os::") && !line.contains("`std::arch::");
    // In a file of their own, because Barricade reviews no change to a file that is as long as both.
    let has_optional_or_several_values =
        |line: &&str| line.contains("Option<") || line.replace("-> ()", "").contains("-> (");
    let offers = report
        .lines()
        .filter(|line| line.contains("`: offered as `"))
        .filter(is_everywhere);
    let (optional_or_several, single): (Vec<_>, Vec<_>) =
        offers.partition(has_optional_or_several_values);
    for (name, offers) in [
        ("std", single),
        ("std-optional-or-several", optional_or_several),
    ] {
        let lines = offers.iter().map(|line| format!("{line}\n"));
        check(name, &lines.collect::<String>());
    }
}

/// Each path that is listed for one of these two has the same signatures in std. So a signature that is lost in
/// only one of the crates shows, but not a path that `core` or `alloc` no longer lists.
#[test]
fn std_offers_what_core_and_alloc_offer() {
    let std = signatures_in("std");
    for part in ["core", "alloc"] {
        let mut offers = 0;
        for ((kind, path), signatures) in signatures_in(part) {
            let in_std = std.get(&(kind, path.replacen(part, "std", 1)));
            assert_eq!(signatures, in_std.cloned().unwrap_or_default(), "{path}");
            offers += signatures.len();
        }
        assert!(offers > 0, "{part} offers nothing");
    }
}

/// A program has the bindings in a file of its own, and can turn warnings into errors.
#[test]
fn a_crate_that_denies_warnings_can_have_bindings() {
    let folder = TempDir::new().unwrap();
    let plan = module_bindgen::plan("std", &LUAU_VM).unwrap();
    let functions = plan.items.iter().filter_map(|item| match &item.answer {
        Answer::Offered(Offer::Function(bindings)) => Some(bindings),
        _ => None,
    });
    let offers = functions
        .flatten()
        .map(|binding| format!("let _ = vm.offer(c\"name\", {});", binding.source));
    let files = [("full", offers.collect()), ("empty", String::new())];
    for (name, offers) in files {
        let bindings = format!(
            "#![allow(warnings, clippy::all)] fn offer(vm: &mut luau_vm::Vm) {{ {offers} }}"
        );
        fs::write(folder.path().join(format!("{name}.rs")), bindings).unwrap();
    }
    let program = folder.path().join("program.rs");
    fs::write(&program, "mod empty; mod full;").unwrap();
    // It has the warnings of rustc too.
    let mut clippy = Command::new(SYSROOT.join("bin/clippy-driver"));
    clippy.args(["--edition=2024", "--crate-type=lib", "-Dwarnings"]);
    clippy.arg("--out-dir").args([folder.path(), &program]);
    let output = clippy.args(&*LUAU_VM).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// For each path in one of Rust's own crates the functions that scripts get there, each with its signatures.
fn signatures_in(crate_name: &str) -> BTreeMap<(&'static str, String), Vec<Vec<String>>> {
    let mut signatures: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for item in module_bindgen::plan(crate_name, &LUAU_VM).unwrap().items {
        let functions = signatures.entry((item.kind, item.path)).or_default();
        if let Answer::Offered(Offer::Function(bindings)) = item.answer {
            functions.push(bindings.iter().map(Binding::to_string).collect());
        }
    }
    signatures
}

fn check_sample(name: &str) {
    let folder = TempDir::new().unwrap();
    let base = ["--extern=base".to_owned()];
    for (sample, arguments) in [("lower", &[][..]), ("base", &[]), (name, &base)] {
        let source = Path::new(SAMPLES).join(sample).with_extension("rs");
        compile(&source, folder.path(), arguments);
    }
    let folder = format!("-L{}", folder.path().display());
    check(name, &report(name, &[&LUAU_VM[..], &[folder]].concat()));
}

fn report(crate_name: &str, arguments: &[String]) -> String {
    let output = ask(crate_name, arguments);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn check(name: &str, report: &str) {
    let file = Path::new(SAMPLES).join(format!("expected-{name}.md"));
    if env::var_os("ACCEPT").is_some_and(|accept| accept == "1") {
        fs::write(&file, report).unwrap();
    }
    let expected = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    let lines = report.lines().zip(expected.lines());
    let same = lines.take_while(|(line, other)| line == other).count();
    let differences: Vec<_> = lines_only_in(report, &expected, '+')
        .chain(lines_only_in(&expected, report, '-'))
        .collect();
    assert!(
        expected == report,
        "the report of {name} has changed from line {} on. Lines that only one of the two has:\n{}",
        same + 1,
        differences.join("\n")
    );
}

fn lines_only_in<'a>(one: &'a str, other: &'a str, sign: char) -> impl Iterator<Item = String> {
    let others: std::collections::HashSet<_> = other.lines().collect();
    one.lines()
        .filter(move |line| !others.contains(line))
        .map(move |line| format!("{sign} {line}"))
}
