//! Compares whole reports and Luau types with the expected ones. After a change that is meant, `ACCEPT=1` writes the new
//! ones, and the difference shows what it does.

#![feature(rustc_private)]
extern crate rustc_driver;

mod common;
#[path = "common/files.rs"]
mod files;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use module_bindgen::{
    cargo,
    plan::{Answer, Binding, HeldType, LuauType, Offer},
};
use tempfile::TempDir;

use common::{LUAU_VM, SYSROOT, ask, ask_for_types, check_types, compile, install_types};
use files::check_file;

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
    let offers = report
        .lines()
        .filter(|line| line.contains("`: offered as `"))
        .filter(is_everywhere);
    check(
        "std",
        &offers.map(|line| format!("{line}\n")).collect::<String>(),
    );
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

/// std uses a crate with this name for itself. An id for the only one that others can name would change with each build.
#[test]
fn a_crate_can_have_the_name_of_one_that_only_std_uses() {
    let folder = TempDir::new().unwrap();
    let source = folder.path().join("hashbrown.rs");
    fs::write(&source, "pub struct Map; pub fn map() -> Map { Map }").unwrap();
    compile(&source, folder.path(), &[]);
    let mut arguments = LUAU_VM.clone();
    let library = folder.path().join("libhashbrown.rlib");
    arguments.push(format!("--extern=hashbrown={}", library.display()));
    let types = printed(ask_for_types("hashbrown", &arguments));
    assert!(types.contains("\"hashbrown::Map\""), "{types}");
}

/// A program has the bindings in a file of its own, and can turn warnings into errors.
#[test]
fn a_crate_that_denies_warnings_can_have_bindings() {
    let folder = TempDir::new().unwrap();
    let plan = module_bindgen::plan("std", &LUAU_VM).unwrap();
    fs::write(folder.path().join("bindings.rs"), plan.bindings()).unwrap();
    let program = folder.path().join("program.rs");
    fs::write(&program, "mod bindings; pub use bindings::MODULE;").unwrap();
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

/// For a function that depends on what the script chooses. The samples have the exact types of such functions.
const WITH_CHOICE: &str = "with a choice of the script";

/// From what the report prints, and without the names of the parameters.
fn signature_in_luau(binding: &Binding) -> String {
    let types = binding.parameters.iter().map(|one| &one.of);
    if types
        .chain([&binding.result])
        .any(|of| has_choice(&of.luau))
    {
        return WITH_CHOICE.to_owned();
    }
    let report = binding.to_string();
    let signature = report.split(", or ").next().unwrap();
    let (parameters, result) = signature[1..].split_once(") -> ").unwrap();
    let parameters = split_at_commas(parameters).into_iter();
    let parameters = parameters.zip(&binding.parameters);
    let parameters: Vec<_> = parameters
        .map(|(rust, parameter)| in_luau(rust, &parameter.of.luau, true))
        .collect();
    let result = in_luau(result, &binding.result.luau, false);
    format!("({}) -> {result}", parameters.join(", "))
}

fn has_choice(of: &LuauType) -> bool {
    match of {
        LuauType::Any | LuauType::Chosen(_) => true,
        LuauType::Held(_, choices) => !choices.is_empty(),
        LuauType::Optional(inside) => has_choice(inside),
        LuauType::Several(all) => all.iter().any(has_choice),
        _ => false,
    }
}

/// Not at those in the parentheses or angle brackets of a type.
fn split_at_commas(types: &str) -> Vec<&str> {
    let mut depth = 0;
    let parts = types.split(|character| {
        match character {
            '(' | '<' => depth += 1,
            ')' | '>' => depth -= 1,
            _ => {}
        }
        character == ',' && depth == 0
    });
    parts.map(str::trim).filter(|of| !of.is_empty()).collect()
}

fn in_luau(rust: &str, luau: &LuauType, is_parameter: bool) -> String {
    let inside = |rust: &str, start, end| {
        let inside = rust.strip_prefix(start)?.strip_suffix(end)?;
        Some(inside.to_owned())
    };
    let of = match (rust, is_parameter) {
        _ if let LuauType::Held(HeldType { path, .. }, _) = luau => {
            // The report has the short name.
            let name = rust.trim_start_matches(['&', ' ']);
            assert!(path.ends_with(name.trim_start_matches("mut ")));
            return path.trim_start_matches("std::").replace("::", "_");
        }
        _ if let LuauType::Optional(of) = luau => {
            let rust = inside(rust, "Option<", ">").unwrap();
            let inside = in_luau(&rust, of, is_parameter);
            return if inside.contains('|') {
                format!("({inside})?")
            } else {
                format!("{inside}?")
            };
        }
        _ if let LuauType::Several(all) = luau => {
            let optional = inside(rust, "Option<", ">");
            let rust = inside(optional.as_deref().unwrap_or(rust), "(", ")").unwrap();
            let all = split_at_commas(&rust)
                .into_iter()
                .zip(all)
                .map(|(rust, of)| match of {
                    LuauType::Optional(of) if optional.is_some() => {
                        format!("{}?", in_luau(rust, of, false))
                    }
                    of => in_luau(rust, of, false),
                });
            return format!("({})", all.collect::<Vec<_>>().join(", "));
        }
        ("()", false) => "()",
        ("bool", _) => "boolean",
        ("&str" | "&[u8]" | "String" | "Vec<u8>", _) => "string",
        ("Vec<String>" | "Vec<Vec<u8>>", false) | ("Vec<&str>" | "Vec<&[u8]>", true) => "{string}",
        ("u64", true) => "number | u64",
        ("i64", true) => "number | i64",
        ("u64", false) => "u64",
        ("i64", false) => "i64",
        ("f64" | "u8" | "u16" | "u32" | "i8" | "i16" | "i32" | "usize" | "isize", _) => "number",
        _ => panic!("std has no such type for scripts yet: {rust}"),
    };
    of.to_owned()
}

/// The functions of a file of types, in its order, each with its path and its signatures.
fn functions_in(types: &str, crate_name: &str) -> Vec<(String, Vec<String>)> {
    let (before, returned) = types.split_once("\nreturn ").unwrap();
    let tables = tables_of_types(before);
    let mut functions = Vec::new();
    let mut path = vec![crate_name.to_owned()];
    for line in returned.lines().skip(1) {
        read_line(line, &tables, &mut path, &mut functions);
    }
    functions
}

/// The functions of a type that scripts hold are in a table before the others.
fn tables_of_types(types: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut tables = BTreeMap::new();
    let mut lines = types.lines();
    while let Some(line) = lines.next() {
        let start = line.strip_prefix("type ");
        if let Some(name) = start.and_then(|line| line.strip_suffix(" = {")) {
            let inside = lines.by_ref().take_while(|line| *line != "}").collect();
            tables.insert(name, inside);
        }
    }
    tables
}

/// `path` is that of the table that the line is in, and then that of the next line.
fn read_line(
    line: &str,
    tables: &BTreeMap<&str, Vec<&str>>,
    path: &mut Vec<String>,
    functions: &mut Vec<(String, Vec<String>)>,
) {
    let line = line.trim();
    if line.starts_with("---") {
        return;
    }
    let Some((name, of)) = line.split_once(": ") else {
        path.pop();
        return;
    };
    path.push(name.trim_matches(['[', ']', '"']).to_owned());
    let of = of.trim_end_matches(',');
    if let Some(inside) = tables.get(of) {
        for line in inside {
            read_line(line, tables, path, functions);
        }
        path.pop();
    } else if of != "{" {
        // That is no other signature, but what a parameter must also be.
        let of = of.replace(" & item", "");
        let signatures = of.split(" & ");
        let signatures = signatures.map(without_names).collect();
        functions.push((path.join("::"), signatures));
        path.pop();
    }
}

fn without_names(signature: &str) -> String {
    // One of several is in parentheses of its own.
    let signature = signature
        .strip_prefix('(')
        .filter(|inside| inside.starts_with('('))
        .map_or(signature, |inside| inside.strip_suffix(')').unwrap());
    let mut words = signature.split(|one: char| !one.is_alphanumeric());
    if signature.starts_with('<') || words.any(|word| word == "any") {
        return WITH_CHOICE.to_owned();
    }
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

/// A host of `luau-vm` can have bare packages, and then the checker must take the same names.
#[test]
fn the_checkers_take_a_bare_name_only_with_the_option_for_it() {
    let folder = TempDir::new().unwrap();
    let write = |file: &str, text: &str| fs::write(folder.path().join(file), text).unwrap();
    write(".luaurc", r#"{ "aliases": { "pears": "./pears" } }"#);
    let types = "return (nil :: any) :: { price: (count: number) -> number }";
    write("pears.luau", &format!("--!strict\n{types}"));
    let check_script = |name: &str, count: &str, options: &[&str]| {
        let script = format!("--!strict\nlocal pears = require(\"{name}\")\npears.price({count})");
        write("main.luau", &script);
        let output = check_types(folder.path(), &[options, &["main.luau"]].concat());
        let errors = String::from_utf8(output.stderr).unwrap();
        (output.status.success(), errors)
    };
    for solver in ["--solver=new", "--solver=old"] {
        let bare = [solver, "--bare-packages"];
        for (count, is_right) in [("2", true), ("\"two\"", false)] {
            let (is_accepted, errors) = check_script("pears", count, &bare);
            assert_eq!(is_accepted, is_right, "{solver}: {errors}");
            assert_eq!(errors.is_empty(), is_right, "{solver}: {errors}");
            assert!(is_right || errors.contains("main.luau(3,"), "{errors}");
            let alias = check_script("@pears", count, &[solver]);
            assert_eq!((is_accepted, errors), alias, "{solver}");
        }
        let (is_accepted, errors) = check_script("pears", "2", &[solver]);
        assert!(!is_accepted, "{solver}");
        assert!(errors.contains("Unknown require"), "{solver}: {errors}");
    }
}

/// For each path in one of Rust's own crates the functions that scripts get there, each with its signatures.
fn signatures_in(crate_name: &str) -> BTreeMap<(&'static str, String), Vec<Vec<String>>> {
    let mut signatures: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for item in module_bindgen::plan(crate_name, &LUAU_VM).unwrap().items {
        // As `core::io::empty` is, though `std::io::empty` is stable.
        if matches!(&item.answer, Answer::NotAvailable(why) if why.contains("not in stable Rust")) {
            continue;
        }
        let functions = signatures.entry((item.kind, item.path)).or_default();
        if let Answer::Offered(Offer::Function(bindings)) = item.answer {
            let printed = bindings.iter().map(Binding::to_string);
            // Where a type's short name is not enough, its path begins with the name of the crate. Without that name, a signature is
            // the same for `core`, `alloc` and `std`.
            let is_in_path = |one: char| one.is_alphanumeric() || one == '_' || one == ':';
            let start = format!("{crate_name}::");
            let printed = printed.map(|one| {
                let paths = one.split_inclusive(|one| !is_in_path(one));
                let paths = paths.map(|path| path.strip_prefix(&start).unwrap_or(path));
                paths.collect::<String>()
            });
            functions.push(printed.collect());
        }
    }
    signatures
}

fn check_sample(name: &str) {
    let folder = TempDir::new().unwrap();
    let base = ["--extern=base".to_owned()];
    for (sample, arguments) in [("lower", &[][..]), ("base", &[]), (name, &base)] {
        let source = sample_path(sample).with_extension("rs");
        compile(&source, folder.path(), arguments);
    }
    let folder = format!("-L{}", folder.path().display());
    let arguments = [&LUAU_VM[..], &[folder]].concat();
    check(name, &report(name, &arguments));
    let types = printed(ask_for_types(name, &arguments));
    check_file(&sample_path(&format!("expected-{name}.luau")), &types);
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
    check_file(&sample_path(&format!("expected-{name}.md")), report);
}

fn sample_path(name: &str) -> PathBuf {
    Path::new(SAMPLES).join(name)
}
