//! Compares the module, as a script finds it on this system, with the report and the Luau types.

use std::{
    collections::{BTreeMap, BTreeSet},
    env::consts::{ARCH, OS},
    io,
    path::{Path, PathBuf},
};

use luau_vm::{Files, Vm};

const REPORT: &str = include_str!("../generated/report.md");
const TYPES: &str = include_str!("../generated/std.luau");

/// Reads `offered` and `refused`, which the test puts in front, and fails at the first difference.
const COMPARE: &str = r#"
local std = require("@rust/std")

local function walk(at, path)
    for name, value in at do
        local inside = path .. "::" .. name
        if type(value) == "table" then
            walk(value, inside)
        else
            assert(type(value) == "function" and offered[inside], inside .. " is not in the report")
            offered[inside] = nil
        end
    end
end
walk(std, "std")
assert(next(offered) == nil, `the module does not have {next(offered)}`)

for path, reasons in refused do
    local at = std
    local names = string.split(path, "::")
    for place = 2, #names - 1 do
        at = if type(at) == "table" then rawget(at, names[place]) else nil
    end
    local name = names[#names]
    -- What is inside a name that is refused has no table, and a table or a function can have the same name.
    if type(at) == "table" and rawget(at, name) == nil then
        local works, message = pcall(function() return at[name] end)
        assert(not works, `{path} is missing in silence`)
        local _, reason = string.match(message, "([^ ]+) is not available: (.*)$")
        assert(table.find(reasons, reason), `{path}: {message}`)
    end
end
"#;

struct NoFiles;

impl Files for NoFiles {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(name.to_owned())
    }
    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }
    fn real_path(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn is_directory(&self, _: &Path) -> bool {
        false
    }
    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }
    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

/// The items of the report on this system: each path, and what is said about it.
fn items() -> impl Iterator<Item = (&'static str, &'static str)> {
    let lines = REPORT.lines().filter_map(|line| line.strip_prefix("- "));
    lines.filter_map(|line| {
        let (line, is_here) = match line.rsplit_once(" (only on ") {
            Some((line, systems)) => (
                line,
                systems
                    .trim_end_matches(')')
                    .split(" and ")
                    .any(is_this_system),
            ),
            None => (line, true),
        };
        let (_, item) = line.split_once(" `")?;
        is_here.then(|| item.split_once("`: ")).flatten()
    })
}

fn is_this_system(system: &str) -> bool {
    match system.split_once(" with ") {
        Some((os, arch)) => os == OS && arch == ARCH,
        None => system == OS || system == ARCH,
    }
}

#[test]
fn the_module_has_the_functions_of_the_report_and_a_reason_for_every_other_name() {
    let mut offered = String::new();
    let mut refused: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (path, answer) in items().filter(|(path, _)| path.starts_with("std::")) {
        if let Some(reason) = answer.strip_prefix("not available: ") {
            refused.entry(path).or_default().push(reason);
        } else if answer.starts_with("offered as ") {
            offered += &format!("[{path:?}] = true, ");
        } else {
            refused
                .entry(path)
                .or_default()
                .push("scripts can use nothing in it");
        }
    }
    assert!(
        !offered.is_empty() && !refused.is_empty(),
        "the report is empty"
    );
    let refused: String = refused
        .iter()
        .map(|(path, reasons)| {
            let reasons = reasons.iter().map(|reason| format!("[=[{reason}]=]"));
            format!(
                "[{path:?}] = {{ {} }},\n",
                reasons.collect::<Vec<_>>().join(", ")
            )
        })
        .collect();
    let script =
        format!("local offered = {{ {offered} }}\nlocal refused = {{ {refused} }}\n{COMPARE}");
    let mut vm = Vm::new().unwrap();
    vm.add_require(
        NoFiles,
        &[rust_std::MODULE],
        luau_vm::Permissions::everything(),
    )
    .unwrap();
    vm.run(c"@main.luau", script.as_bytes()).unwrap();
}

/// On all systems, because the types are for all of them. `module-bindgen` compares the signatures.
#[test]
fn the_types_have_as_many_functions_as_the_report() {
    let lines = REPORT
        .lines()
        .filter(|line| line.contains("`: offered as `"));
    let paths: BTreeSet<_> = lines.filter_map(|line| line.split('`').nth(1)).collect();
    let (before, returned) = TYPES.split_once("\nreturn ").unwrap();
    let counts = function_counts_by_table(before);
    let functions = returned.lines().map(|line| {
        let of_type = line
            .split_once(": ")
            .map(|(_, of)| of.trim_end_matches(','));
        match of_type.and_then(|of| counts.get(of)) {
            Some(functions) => *functions,
            None => usize::from(is_function(line)),
        }
    });
    assert_eq!(functions.sum::<usize>(), paths.len());
}

/// The functions of a type that scripts hold are in a table before the others. This has how many, by the name of the table, such as
/// `time_DurationFunctions`.
fn function_counts_by_table(types: &str) -> BTreeMap<&str, usize> {
    let mut lines = types.lines();
    let mut functions = BTreeMap::new();
    while let Some(line) = lines.next() {
        let name = line
            .strip_prefix("type ")
            .and_then(|line| line.strip_suffix(" = {"));
        if let Some(name) = name {
            let inside = lines.by_ref().take_while(|line| *line != "}");
            functions.insert(name, inside.filter(|line| is_function(line)).count());
        }
    }
    functions
}

fn is_function(line: &str) -> bool {
    !line.trim_start().starts_with("---") && line.contains(") -> ")
}
