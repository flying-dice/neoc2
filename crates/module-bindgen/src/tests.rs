//! Only what `requirements/features` cannot show from outside.

use std::{
    collections::HashSet,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use rustdoc_types::ItemEnum;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    Plan,
    crates::{Crates, Place, members},
    judge::{Question, Rustc},
    plan,
    plan::Location,
    public::{is_public, public_items},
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
}

#[test]
fn an_alias_of_itself_in_a_damaged_file_stops_nothing() {
    let sample = Sample::new();
    let file = &sample.files[0];
    let mut description: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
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

#[test]
fn an_error_about_the_crate_itself_stops_everything() {
    // rustc goes on after this name, and refuses the path too.
    let rustc = Rustc {
        crate_name: "self",
        arguments: &[],
    };
    let path = Location {
        path: "core::nothing".to_owned(),
        only_on: Vec::new(),
    };
    let question = |path: &Location| Question::path(path, &ItemEnum::ExternType);
    let settled = rustc.settle(vec![path], question, |_, _| None);
    let error = settled.err().unwrap().to_string();
    assert!(error.contains("extern crate"), "{error}");
}

/// Takes half a minute, 1.3 GB of memory and the component `rust-src`.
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
        let report = plan(&files, &[]).unwrap().to_string();
        assert_eq!(report, plan(&files, &[]).unwrap().to_string());
        // core adds this one to a primitive type. std's file repeats it, and alloc has no such type.
        let times = report.matches("::primitive::bool::then`: ").count();
        assert_eq!(times, usize::from(files[0] != &alloc));
        fs::write(files[0].with_extension("md"), report).unwrap();
        println!("{}", files[0].with_extension("md").display());
    }
}

/// The sample and the crates below it, compiled and described.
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
        // A crate comes after those it uses.
        for name in ["lower", "base", "sample"] {
            let compile = |program: &str, output: &[&str]| {
                run(Command::new(program)
                    .args(["--edition=2024", "--crate-type=lib", "--cap-lints=allow"])
                    .arg(Path::new(SAMPLE).join(name).with_extension("rs"))
                    .args(output)
                    .args(&rustc_arguments)
                    .arg("--out-dir")
                    .arg(dir.path())
                    .env("RUSTC_BOOTSTRAP", "1"));
            };
            compile("rustc", &["--emit=metadata"]);
            compile("rustdoc", &RUSTDOC_JSON);
            let file = dir.path().join(name).with_extension("json");
            let library = dir.path().join(format!("lib{name}.rmeta"));
            rustc_arguments.push(format!("--extern={name}={}", library.display()).into());
            files.insert(0, file);
        }
        Self {
            _dir: dir,
            files,
            rustc_arguments,
        }
    }

    fn plan(&self) -> Plan {
        plan(&self.files, &self.rustc_arguments).unwrap()
    }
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

/// The public items that the search missed. It takes one step from everything that was found, instead
/// of following paths as the search does: what is in something public is public.
fn without_answer(files: &[impl AsRef<Path>], rustc_arguments: &[OsString]) -> Vec<String> {
    let crates = &Crates::read(files).unwrap();
    let rustc = Rustc {
        crate_name: crates.name(),
        arguments: rustc_arguments,
    };
    let found = public_items(crates, &rustc).unwrap();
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

/// The public items that are written in this one or in its `impl` blocks. Files also repeat items of
/// other crates, which are left out here.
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
    places.retain(|&place| {
        let item = crates.item(place);
        item.crate_id == 0 && is_public(item) && crates.name_in_module(place).is_some()
    });
    places
}
