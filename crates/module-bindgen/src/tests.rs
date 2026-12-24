//! Only what `requirements/features` cannot show from outside.

use std::{
    collections::{BTreeMap, HashSet},
    env,
    ffi::OsString,
    fs, iter,
    path::{Path, PathBuf},
    process::Command,
};

use rustdoc_types::ItemEnum;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    Plan,
    crates::{Crates, Place, members},
    file::parse,
    judge::{Question, Rustc},
    modules::is_public,
    plan,
    plan::{Location, MOST_PARAMETERS, NUMBERS},
    public::{Found, public_items},
};

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sample");

/// Fails when a rule or rustc changes an answer, so that the review shows what that does. To accept
/// the change, run it with `ACCEPT=1`.
#[test]
fn every_case_has_the_answer_that_is_written_down() {
    let report = Sample::new().plan().to_string();
    let expected = Path::new(SAMPLE).join("sample.md");
    if env::var_os("ACCEPT").is_some_and(|accept| accept == "1") {
        fs::write(&expected, &report).unwrap();
    }
    let expected = fs::read_to_string(expected).unwrap().replace("\r\n", "\n");
    assert_eq!(
        report, expected,
        "an answer has changed: ACCEPT=1 writes the new ones to sample.md, to review them in git"
    );
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let mut sample = Sample::new();
    let expected = sample.plan().to_string();
    assert_eq!(sample.plan().to_string(), expected);
    // The first file is the crate to make a module of. The order of the others says nothing.
    sample.files[1..].reverse();
    assert_eq!(sample.plan().to_string(), expected);
}

#[test]
fn every_public_item_of_the_sample_has_an_answer() {
    let sample = Sample::new();
    let missed = without_answer(&sample.files, &sample.rustc_arguments);
    assert_eq!(missed, <[String; 0]>::default());
    let lost = lost_paths(&sample.files, &sample.rustc_arguments);
    assert_eq!(lost, <[String; 0]>::default());
}

/// Following every way would never end.
#[test]
fn many_ways_lead_to_one_module() {
    let mut source = String::new();
    // Each of these offers all others.
    for number in 0..12 {
        source += &format!("pub mod m{number} {{ pub use super::*; pub fn f{number}() {{}} }}\n");
    }
    // Each pair doubles the ways to what is below it.
    for number in 0..30 {
        let below = number + 1;
        for side in ["left", "right"] {
            source += &format!(
                "mod {side}{number} {{ pub use super::{{left{below}::*, right{below}::*}}; }}\n"
            );
        }
    }
    source += "mod left30 { pub fn last() {} } mod right30 { pub use super::left30::*; }\n";
    source += "pub use left0::*;";

    let dir = TempDir::new().unwrap();
    let file = dir.path().join("maze.rs");
    fs::write(&file, source).unwrap();
    let arguments = [format!("-L{}", dir.path().display()).into()];
    let json = compile(&file, dir.path(), &arguments, &[]);
    let report = plan(&[json], &arguments).unwrap().to_string();
    for path in ["maze::m11::f11", "maze::last"] {
        let line = format!("- function `{path}`: offered as `() -> ()`");
        assert!(
            report.lines().any(|other| other.starts_with(&line)),
            "{report}"
        );
    }
}

/// As when an old version of a crate passes on what a new one has.
#[test]
fn a_crate_can_use_another_version_of_itself() {
    let sample = Sample::new();
    let library = sample.prices().with_file_name("libprices.rmeta");
    let mut arguments = sample.rustc_arguments.clone();
    arguments.push(format!("--extern=prices={}", library.display()).into());
    let report = plan(&[sample.prices()], &arguments).unwrap().to_string();
    for answer in [
        "- function `prices::price`: offered as `() -> i32`\n",
        "- re-export `prices::old_price`: not available yet: rustdoc's JSON",
    ] {
        assert!(report.contains(answer), "{report}");
    }
}

/// Private items explain more, but give nobody more.
#[test]
fn private_items_can_be_described() {
    let dir = TempDir::new().unwrap();
    let arguments = [format!("-L{}", dir.path().display()).into()];
    let private = ["--document-private-items"];
    let json = compile(&source("private"), dir.path(), &arguments, &private);
    let report = plan(&[json], &arguments).unwrap().to_string();
    let items = report.lines().filter(|line| line.starts_with("- "));
    let expected = [
        "- module `private`: offered",
        "- struct `private::Open`: not available yet: it is or uses a Rust object",
        // The rules see nothing wrong with the type, so rustc has to refuse it.
        "- function `private::fail`: not available: rustc refuses it: type `private::Broken` is private",
        "- function `private::name`: offered as `() -> ()`",
    ];
    assert_eq!(items.collect::<Vec<_>>(), expected);
}

/// The rules offer what `luau-vm` can take, and it has no list of that.
#[test]
fn luau_vm_takes_what_the_rules_offer() {
    let mut vm = luau_vm::Vm::new().unwrap();
    macro_rules! offer_numbers {
        ($($Number:ident)*) => {{
            $(vm.offer(c"number", |number: $Number| number).unwrap();)*
            [$(stringify!($Number)),*]
        }};
    }
    macro_rules! offer_with_parameters {
        ($($name:ident)*) => {{
            vm.offer(c"most", |$($name: &str),*| { let _ = [$($name),*]; }).unwrap();
            [$(stringify!($name)),*].len()
        }};
    }
    fn borrow(text: &str) -> &str {
        text
    }
    vm.offer(c"borrow", borrow).unwrap();
    vm.offer(c"own", |text: &str| text.to_owned()).unwrap();
    let numbers = offer_numbers!(f64 i8 i16 i32 i64 isize u8 u16 u32 u64 usize);
    assert_eq!(numbers, NUMBERS);
    let parameters = offer_with_parameters!(a b c d e f g h);
    assert_eq!(parameters, MOST_PARAMETERS);
}

#[test]
fn an_alias_of_itself_in_a_damaged_file_stops_nothing() {
    let sample = Sample::new();
    let file = &sample.files[0];
    let mut description: Value = parse(&fs::read_to_string(file).unwrap()).unwrap();
    let items = description["index"].as_object_mut().unwrap();
    let (id, alias) = items
        .iter_mut()
        .find(|(_, item)| item["name"] == "Lent")
        .unwrap();
    let id: u32 = id.parse().unwrap();
    alias["inner"]["type_alias"]["type"] =
        json!({ "resolved_path": { "path": "Lent", "id": id, "args": null } });
    fs::write(file, description.to_string()).unwrap();
    let report = sample.plan().to_string();
    let answer =
        "- function `sample::offered::text_through_an_alias`: not available yet: rustdoc's JSON";
    assert!(report.contains(answer), "{report}");
}

/// Every later step can go as deep as the types, and has no more than the usual stack for that.
#[test]
fn a_file_with_too_many_levels_is_refused() {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("deep.json");
    for (levels, error) in [(512, "missing field"), (513, "more than 512 levels deep")] {
        let list = "[".repeat(levels - 1) + &"]".repeat(levels - 1);
        // What is in a text does not count.
        fs::write(&file, format!(r#"{{ "\"[[": {list} }}"#)).unwrap();
        let refused = plan(&[&file], &[]).err().unwrap().to_string();
        assert!(refused.contains(error), "{refused}");
    }
}

#[test]
fn nothing_can_follow_the_json() {
    assert!(parse::<Value>("{}").is_ok());
    assert!(parse::<Value>("{} {}").is_err());
}

/// Else rustc would seem to have accepted all.
#[test]
fn what_keeps_rustc_from_judging_stops_everything() {
    let arguments = ["--print=cfg".into()];
    for (crate_name, arguments, error) in [
        // rustc goes on after this name, and refuses the path too.
        ("self", &[][..], "extern crate"),
        ("core", &arguments, "compiled nothing"),
    ] {
        let rustc = Rustc {
            crate_name,
            arguments,
        };
        let path = Location {
            path: "core::nothing".to_owned(),
            only_on: Vec::new(),
        };
        let question = |path: &Location| Question::path(path, &ItemEnum::ExternType);
        let settled = rustc.settle(vec![path], question, |_, _| None);
        let stopped = settled.err().unwrap().to_string();
        assert!(stopped.contains(error), "{stopped}");
    }
}

/// Takes a minute, 1.3 GB of memory and the component `rust-src`.
#[test]
#[ignore = "describes all of std, which is slow"]
fn every_public_item_of_std_has_an_answer() {
    let [core, alloc, std] = describe_std();
    // Its prelude takes everything from core's with `*`, but has a `panic!` of its own.
    let hidden_in_std = ["panic in v1"];
    for (files, hidden) in [
        (vec![&core], &[][..]),
        (vec![&alloc, &core], &[]),
        (vec![&std, &core, &alloc], &hidden_in_std),
    ] {
        assert_eq!(without_answer(&files, &[]), hidden);
        assert_eq!(lost_paths(&files, &[]), <[String; 0]>::default());
        let report = plan(&files, &[]).unwrap().to_string();
        assert_eq!(report, plan(&files, &[]).unwrap().to_string());
        // core adds these to primitive types. std's file repeats them, and alloc has no such types.
        for function in ["::primitive::bool::then`: ", " `slice::first`: "] {
            let times = report.matches(function).count();
            assert_eq!(times, usize::from(files[0] != &alloc), "{function}");
        }
        fs::write(files[0].with_extension("md"), report).unwrap();
        println!("{}", files[0].with_extension("md").display());
    }
}

fn source(name: &str) -> PathBuf {
    Path::new(SAMPLE).join(name).with_extension("rs")
}

/// The sample and the crates that it uses, compiled and described.
struct Sample {
    _dir: TempDir,
    /// The sample's own is the first.
    files: Vec<PathBuf>,
    rustc_arguments: Vec<OsString>,
}

impl Sample {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let mut files = Vec::new();
        let mut rustc_arguments = vec![format!("-L{}", dir.path().display()).into()];
        // Two versions of one crate, of which only the new one uses the other.
        for version in ["old", "new"] {
            let folder = dir.path().join(version);
            let mut arguments = rustc_arguments.clone();
            arguments.push(format!("--cfg={version}").into());
            arguments.push(format!("-Cmetadata={version}").into());
            let file = compile(&source("prices"), &folder, &arguments, &[]);
            if version == "new" {
                files.push(file); // Two files of one crate are refused.
            }
            rustc_arguments.push(format!("-L{}", folder.display()).into());
            let library = folder.join("libprices.rmeta");
            rustc_arguments.push(format!("--extern={version}={}", library.display()).into());
        }
        // A crate comes after those it uses.
        for name in ["hashbrown", "lower", "base", "sample"] {
            let mut arguments = rustc_arguments.clone();
            arguments.push("--cfg=feature=\"on\"".into());
            let only_described = ["--cfg=feature=\"off\""];
            let file = compile(&source(name), dir.path(), &arguments, &only_described);
            files.insert(0, file);
            let library = dir.path().join(format!("lib{name}.rmeta"));
            rustc_arguments.push(format!("--extern={name}={}", library.display()).into());
        }
        Self {
            _dir: dir,
            files,
            rustc_arguments,
        }
    }

    /// The file of the new `prices`.
    fn prices(&self) -> &Path {
        self.files.last().unwrap()
    }

    fn plan(&self) -> Plan {
        plan(&self.files, &self.rustc_arguments).unwrap()
    }
}

/// Compiles a crate into the folder, and describes it. This gives rustdoc's file.
fn compile(
    source: &Path,
    dir: &Path,
    rustc_arguments: &[OsString],
    rustdoc_arguments: &[&str],
) -> PathBuf {
    let json = [&RUSTDOC_JSON, rustdoc_arguments].concat();
    for (program, output) in [("rustc", &["--emit=metadata"][..]), ("rustdoc", &json)] {
        run(Command::new(program)
            .args(["--edition=2024", "--crate-type=lib", "--cap-lints=allow"])
            .arg(source)
            .args(output)
            .args(rustc_arguments)
            .arg("--out-dir")
            .arg(dir)
            .env("RUSTC_BOOTSTRAP", "1"));
    }
    let name = source.file_stem().unwrap();
    dir.join(name).with_extension("json")
}

const RUSTDOC_JSON: [&str; 3] = ["-Zunstable-options", "--output-format", "json"];

/// The files for core, alloc and std.
fn describe_std() -> [PathBuf; 3] {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .unwrap();
    let sysroot = String::from_utf8(sysroot.stdout).unwrap();
    let library = Path::new(sysroot.trim()).join("lib/rustlib/src/rust/library");
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/std");
    ["core", "alloc", "std"].map(|name| {
        let mut command = Command::new(env!("CARGO"));
        command.args(["rustdoc", "--package", name]);
        if name == "std" {
            // Without a way to panic, std does not compile.
            command.args(["--features", "panic-unwind,backtrace"]);
        }
        run(command
            .arg("--")
            .args(RUSTDOC_JSON)
            .current_dir(&library)
            .env("CARGO_TARGET_DIR", &target)
            .env("RUSTC_BOOTSTRAP", "1"));
        target.join("doc").join(name).with_extension("json")
    })
}

fn run(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?} failed");
}

/// What the search finds of a crate.
fn search(
    files: &[impl AsRef<Path>],
    rustc_arguments: &[OsString],
) -> (Crates, BTreeMap<Place, Found>) {
    let crates = Crates::read(files).unwrap();
    let rustc = Rustc {
        crate_name: crates.name(),
        arguments: rustc_arguments,
    };
    let found = public_items(&crates, &rustc).unwrap();
    (crates, found)
}

/// The paths that the plan has more or less often than the search has found them.
fn lost_paths(files: &[impl AsRef<Path>], rustc_arguments: &[OsString]) -> Vec<String> {
    let mut times: BTreeMap<(String, u8), isize> = BTreeMap::new();
    let (crates, found) = search(files, rustc_arguments);
    for (&place, found) in &found {
        let kind = crates.item(place).inner.item_kind() as u8;
        for location in found.locations() {
            *times.entry((location.path, kind)).or_default() += 1;
        }
    }
    for item in plan(files, rustc_arguments).unwrap().items {
        for location in iter::once(item.location).chain(item.also) {
            *times.entry((location.path, item.kind as u8)).or_default() -= 1;
        }
    }
    let lost = times.into_iter().filter(|(_, times)| *times != 0);
    lost.map(|((path, _), times)| format!("{path}: {times}"))
        .collect()
}

/// The public items that the search missed. It takes one step from everything that was found, instead
/// of following paths as the search does: what is in something public is public.
fn without_answer(files: &[impl AsRef<Path>], rustc_arguments: &[OsString]) -> Vec<String> {
    let (crates, found) = search(files, rustc_arguments);
    let crates = &crates;
    let places = found.keys().flat_map(|&place| crates.every_place(place));
    let mut containers: Vec<Place> = places.collect();
    let mut seen = HashSet::new();
    let mut missed = Vec::new();
    while let Some(container) = containers.pop() {
        if !seen.insert(container) {
            continue;
        }
        for place in contents(crates, container) {
            let target = crates.leads_to(place);
            match (&crates.item(place).inner, target) {
                // The module need not be public, but what is in there is.
                (ItemEnum::Use(reexport), Some(module)) if reexport.is_glob => {
                    containers.push(module);
                }
                _ if found.contains_key(&target.unwrap_or(place)) => {}
                _ if is_repeated(crates, container, place, &found) => {}
                _ => {
                    let [item, container] =
                        [place, container].map(|place| crates.name_in_module(place).unwrap());
                    missed.push(format!("{item} in {container}"));
                }
            }
        }
    }
    missed
}

/// Whether the search found what this one repeats: each file has what other crates add to a primitive
/// type, and one of them is enough.
fn is_repeated(
    crates: &Crates,
    primitive: Place,
    method: Place,
    found: &BTreeMap<Place, Found>,
) -> bool {
    let name = crates.name_in_module(method);
    let places = crates.every_place(primitive).into_iter();
    let mut methods = places.flat_map(|place| contents(crates, place));
    crates.item(method).crate_id != 0
        && methods.any(|other| found.contains_key(&other) && crates.name_in_module(other) == name)
}

/// The public items that are written in this one or in its `impl` blocks.
fn contents(crates: &Crates, container: Place) -> Vec<Place> {
    let item = &crates.item(container).inner;
    let parts = members(item);
    let mut ids = match item {
        ItemEnum::Module(module) => module.items.clone(),
        _ => parts.own,
    };
    for &id in parts.implementations {
        if let ItemEnum::Impl(block) = &crates.item(Place { id, ..container }).inner
            && block.trait_.is_none()
        {
            ids.extend(&block.items);
        }
    }
    let mut places: Vec<Place> = ids.iter().map(|&id| Place { id, ..container }).collect();
    places.retain(|&place| is_public(crates.item(place)) && crates.name_in_module(place).is_some());
    places
}
