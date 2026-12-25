//! Compares whole reports and Luau types with the expected ones. After a change that is meant, `ACCEPT=1` writes the new
//! ones, and the difference shows what it does.

#![feature(rustc_private)]
extern crate rustc_driver;

mod common;

use std::{
    collections::BTreeMap,
    env, fs,
    path::Path,
    process::{Command, Output},
};

use module_bindgen::{
    cargo,
    plan::{Answer, Binding, Offer},
};
use tempfile::TempDir;

use common::{LUAU_VM, SYSROOT, ask, ask_for_types, check_types, compile, install_types};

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

/// The report says it in Rust, the types in Luau.
#[test]
fn the_types_of_std_have_the_functions_of_its_report() {
    let plan = module_bindgen::plan("std", &LUAU_VM).unwrap();
    let mut in_report = Vec::new();
    for item in &plan.items {
        if let Answer::Offered(Offer::Function(bindings)) = &item.answer {
            let signatures: Vec<_> = bindings.iter().map(signature_in_luau).collect();
            in_report.push((item.path_in_report(), signatures));
        }
    }
    assert!(!in_report.is_empty(), "std offers nothing");
    let types = plan.luau_types();
    assert_eq!(functions_in(&types, "std"), in_report);
    check_with_both_checkers("std", &types);
}

/// From what the report prints, and without the names of the parameters.
fn signature_in_luau(binding: &Binding) -> String {
    let report = binding.to_string();
    let signature = report.split(", or ").next().unwrap();
    let (parameters, result) = signature[1..].split_once(") -> ").unwrap();
    let parameters = parameters.split(", ").filter(|of| !of.is_empty());
    let parameters: Vec<_> = parameters.map(|of| in_luau(of, true)).collect();
    format!("({}) -> {}", parameters.join(", "), in_luau(result, false))
}

fn in_luau(of: &str, is_parameter: bool) -> String {
    if let Some(of) = inside(of, "Option<", ">") {
        let of = in_luau(of, is_parameter);
        return if of.contains('|') {
            format!("({of})?")
        } else {
            format!("{of}?")
        };
    }
    if let Some(several) = inside(of, "(", ")").filter(|several| !several.is_empty()) {
        let several = several.split(", ").map(|of| in_luau(of, is_parameter));
        return format!("({})", several.collect::<Vec<_>>().join(", "));
    }
    let luau = match (of, is_parameter) {
        ("()", false) => "()",
        ("bool", _) => "boolean",
        ("&str" | "&[u8]" | "String" | "Vec<u8>", _) => "string",
        ("Vec<String>" | "Vec<Vec<u8>>", false) | ("Vec<&str>" | "Vec<&[u8]>", true) => "{string}",
        ("u64", true) => "number | u64",
        ("i64", true) => "number | i64",
        ("u64", false) => "u64",
        ("i64", false) => "i64",
        ("f64" | "u8" | "u16" | "u32" | "i8" | "i16" | "i32" | "usize" | "isize", _) => "number",
        _ => panic!("std has no such type for scripts yet: {of}"),
    };
    luau.to_owned()
}

fn inside<'a>(of: &'a str, start: &str, end: &str) -> Option<&'a str> {
    of.strip_prefix(start)?.strip_suffix(end)
}

/// The functions of a file of types, in its order, each with its path and its signatures.
fn functions_in(types: &str, crate_name: &str) -> Vec<(String, Vec<String>)> {
    let mut functions = Vec::new();
    let mut path = vec![crate_name.to_owned()];
    let lines = types.lines().map(str::trim);
    for line in lines
        .skip_while(|line| !line.starts_with("return "))
        .skip(1)
    {
        if line.starts_with("---") {
            continue;
        }
        let Some((name, of)) = line.split_once(": ") else {
            path.pop();
            continue;
        };
        path.push(name.trim_matches(['[', ']', '"']).to_owned());
        if of != "{" {
            let signatures = of.trim_end_matches(',').split(" & ");
            let signatures = signatures.map(without_names).collect();
            functions.push((path.join("::"), signatures));
            path.pop();
        }
    }
    functions
}

fn without_names(signature: &str) -> String {
    // One of several is in parentheses of its own.
    let signature = signature
        .strip_prefix('(')
        .filter(|inside| inside.starts_with('('))
        .map_or(signature, |inside| inside.strip_suffix(')').unwrap());
    let (parameters, result) = signature[1..].split_once(") -> ").unwrap();
    let parameters = parameters.split(", ");
    let parameters = parameters.map(|one| one.split_once(": ").map_or(one, |(_, of)| of));
    format!(
        "({}) -> {result}",
        parameters.collect::<Vec<_>>().join(", ")
    )
}

/// Luau has two checkers, and an editor can use the older one.
fn check_with_both_checkers(crate_name: &str, types: &str) {
    let folder = TempDir::new().unwrap();
    install_types(folder.path(), crate_name, types.as_bytes());
    let script = format!("--!strict\nprint(require(\"@rust/{crate_name}\"))");
    fs::write(folder.path().join("main.luau"), script).unwrap();
    for solver in ["--solver=new", "--solver=old"] {
        let output = check_types(folder.path(), &[solver, "main.luau"]);
        assert!(output.status.success(), "{solver}: {output:?}");
        assert_eq!(output.stderr, b"", "{solver}: {output:?}");
    }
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
    let arguments = [&LUAU_VM[..], &[folder]].concat();
    check(name, &report(name, &arguments));
    let types = printed(ask_for_types(name, &arguments));
    check_file(&format!("expected-{name}.luau"), &types);
    check_with_both_checkers(name, &types);
}

fn report(crate_name: &str, arguments: &[String]) -> String {
    printed(ask(crate_name, arguments))
}

fn printed(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn check(name: &str, report: &str) {
    check_file(&format!("expected-{name}.md"), report);
}

fn check_file(name: &str, printed: &str) {
    let file = Path::new(SAMPLES).join(name);
    if env::var_os("ACCEPT").is_some_and(|accept| accept == "1") {
        fs::write(&file, printed).unwrap();
    }
    let expected = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    let lines = printed.lines().zip(expected.lines());
    let same = lines.take_while(|(line, other)| line == other).count();
    let differences: Vec<_> = lines_only_in(printed, &expected, '+')
        .chain(lines_only_in(&expected, printed, '-'))
        .collect();
    assert!(
        expected == printed,
        "{name} has changed from line {} on. Lines that only one of the two has:\n{}",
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
