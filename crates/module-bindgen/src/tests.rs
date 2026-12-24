//! Only what `requirements/features` cannot show from outside.

use std::{
    collections::HashSet,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use rustdoc_types::{Id, Item, ItemEnum};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    Plan,
    crates::{Crates, Place, members},
    judge::Rustc,
    plan,
    public::{Found, Namespace, is_public, namespaces, public_items},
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

/// Takes half a minute, 1.3 GB of memory and the component `rust-src`.
#[test]
#[ignore = "describes all of std, which is slow"]
fn every_public_item_of_std_has_an_answer() {
    let [core, alloc, std] = describe_std();
    for files in [vec![&core], vec![&alloc, &core], vec![&std, &core, &alloc]] {
        assert_eq!(without_answer(&files, &[]), <[String; 0]>::default());
        let report = plan(&files, &[]).unwrap().to_string();
        assert_eq!(report, plan(&files, &[]).unwrap().to_string());
        // std's file repeats what core adds to a primitive type.
        let method = "::primitive::bool::then`: ";
        assert!(
            report.matches(method).count() <= 1,
            "{method} is there twice"
        );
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

/// The public items that the search missed, by name. It takes one step from everything that was
/// found, instead of following paths as the search does: what is in something public is public.
fn without_answer(files: &[impl AsRef<Path>], rustc_arguments: &[OsString]) -> Vec<String> {
    let crates = &Crates::read(files).unwrap();
    let rustc = Rustc {
        crate_name: crates.name(),
        arguments: rustc_arguments,
    };
    let found = public_items(crates, &rustc).unwrap();
    let name = |place| crates.item(place).name.as_deref().unwrap_or_default();
    // Another file can say the same about what a third crate adds to a primitive type.
    let found_paths = found.values().flat_map(Found::locations);
    let found_ends: HashSet<String> = found_paths
        .map(|location| {
            let end: Vec<&str> = location.path.rsplitn(3, "::").take(2).collect();
            end.join(" of ")
        })
        .collect();
    let places = found.keys().flat_map(|&place| crates.every_place(place));
    // What is inside the last one is public, unless one of those before it, which take it over with
    // `*`, has the name for itself.
    let mut inside: Vec<Vec<Place>> = places.map(|place| vec![place]).collect();
    let mut missed = Vec::new();
    while let Some(modules) = inside.pop() {
        let (&container, importers) = modules.split_last().unwrap();
        for place in contents(crates, container) {
            let target = crates.leads_to(place).unwrap_or(place);
            if is_glob(crates.item(place)) && target != place {
                if !modules.contains(&target) {
                    inside.push([&modules[..], &[target]].concat());
                }
                continue;
            }
            let names = names(crates, place);
            let is_hidden = importers
                .iter()
                .flat_map(|&importer| contents(crates, importer))
                .any(|other| {
                    self::names(crates, other)
                        .iter()
                        .any(|name| names.contains(name))
                });
            let end = format!("{} of {}", name(place), name(container));
            let is_told_twice = crates.item(place).crate_id != 0 && found_ends.contains(&end);
            if !is_hidden && !found.contains_key(&target) && !is_told_twice {
                missed.push(end);
            }
        }
    }
    missed
}

/// The public items that are written in this one, and those of its `impl` blocks, whichever crate
/// has them.
fn contents(crates: &Crates, container: Place) -> Vec<Place> {
    let place = |&id: &Id| Place { id, ..container };
    let item = &crates.item(container).inner;
    let parts = members(item);
    let mut items: Vec<Place> = match item {
        ItemEnum::Module(module) => module.items.iter().map(place).collect(),
        _ => parts.own.iter().map(place).collect(),
    };
    for block in parts.implementations {
        if let ItemEnum::Impl(block) = &crates.item(place(block)).inner
            && block.trait_.is_none()
        {
            items.extend(block.items.iter().map(place));
        }
    }
    items.retain(|&place| {
        let item = crates.item(place);
        is_public(item) && (is_glob(item) || crates.name_in_module(place).is_some())
    });
    items
}

/// The names that a named item takes in its module.
fn names(crates: &Crates, place: Place) -> Vec<(&str, Namespace)> {
    let target = crates.leads_to(place).unwrap_or(place);
    let name = crates
        .name_in_module(place)
        .filter(|_| !is_glob(crates.item(place)));
    let namespaces = namespaces(crates, target).iter();
    name.into_iter()
        .flat_map(|name| namespaces.clone().map(move |&namespace| (name, namespace)))
        .collect()
}

fn is_glob(item: &Item) -> bool {
    matches!(&item.inner, ItemEnum::Use(reexport) if reexport.is_glob)
}
