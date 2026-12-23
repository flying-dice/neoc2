//! Only what `requirements/features` cannot show from outside.

use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use rustdoc_types::{Id, ItemEnum, Visibility};
use tempfile::TempDir;

use crate::{
    crates::{Crates, Place},
    decide,
    public::{Found, members, public_items},
};

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sample");

/// Fails when a rule changes, so that the review shows what that does. To accept the change, run
/// it with `ACCEPT=1`.
#[test]
fn every_rule_answers_as_written_down() {
    let report = decide::plan(&sample()).to_string();
    let expected = Path::new(SAMPLE).join("sample.md");
    if env::var_os("ACCEPT").is_some() {
        fs::write(&expected, &report).unwrap();
    }
    let expected = fs::read_to_string(expected).unwrap().replace("\r\n", "\n");
    assert_eq!(
        report, expected,
        "run it with ACCEPT=1 to see the difference in git"
    );
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let report = || decide::plan(&sample()).to_string();
    assert_eq!(report(), report());
}

#[test]
fn every_public_item_of_the_sample_has_an_answer() {
    assert_eq!(without_answer(&sample()), <[String; 0]>::default());
}

/// Takes half a minute, 1.3 GB of memory and the component `rust-src`.
#[test]
#[ignore = "describes all of std, which is slow"]
fn every_public_item_of_std_has_an_answer() {
    let [core, alloc, std] = describe_std();
    for files in [vec![&core], vec![&alloc, &core], vec![&std, &core, &alloc]] {
        let crates = Crates::read(&files).unwrap();
        assert_eq!(without_answer(&crates), <[String; 0]>::default());
        let report = decide::plan(&crates).to_string();
        assert_eq!(
            report,
            decide::plan(&Crates::read(&files).unwrap()).to_string()
        );
        fs::write(files[0].with_extension("md"), report).unwrap();
        println!("{}", files[0].with_extension("md").display());
    }
}

fn sample() -> Crates {
    let dir = TempDir::new().unwrap();
    let source = |name: &str| Path::new(SAMPLE).join(name).with_extension("rs");
    let compiler = |program: &str, name: &str| {
        let mut command = Command::new(program);
        command
            .args(["--edition", "2024", "--crate-type", "lib"])
            .arg(source(name))
            .current_dir(dir.path())
            .env("RUSTC_BOOTSTRAP", "1");
        command
    };
    let describe = |name: &str| {
        let mut command = compiler("rustdoc", name);
        command.args(["-Zunstable-options", "--output-format", "json", "-o", "."]);
        command
    };
    run(compiler("rustc", "base").args(["--emit", "metadata"]));
    run(&mut describe("base"));
    run(describe("sample").args(["--extern", "base=libbase.rmeta"]));
    Crates::read(&[dir.path().join("sample.json"), dir.path().join("base.json")]).unwrap()
}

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
            .args(["--", "-Zunstable-options", "--output-format", "json"])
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
fn without_answer(crates: &Crates) -> Vec<String> {
    let found = public_items(crates);
    let mut inside: Vec<Place> = found
        .keys()
        .flat_map(|&place| crates.every_place(place))
        .collect();
    let public: HashSet<Place> = inside.iter().copied().collect();
    let mut seen = public.clone();
    let mut missed = Vec::new();
    while let Some(container) = inside.pop() {
        for id in contents(crates, container) {
            let place = Place { id, ..container };
            let item = crates.item(place);
            let target = match &item.inner {
                ItemEnum::Use(reexport) => {
                    match crates.reexported(container.krate, reexport) {
                        // What is in there is public too, unless another item of its name hides it.
                        Some(target) if reexport.is_glob => {
                            if seen.insert(target) {
                                inside.push(target);
                            }
                            continue;
                        }
                        target => target.unwrap_or(place),
                    }
                }
                ItemEnum::ExternCrate { name, .. } => crates.named(name).unwrap_or(place),
                ItemEnum::Primitive(primitive) => crates.primitive(&primitive.name).unwrap(),
                _ => place,
            };
            let can_be_hidden = !public.contains(&container);
            if !found.contains_key(&target)
                && !(can_be_hidden && has_name_of_another(crates, &found, target))
            {
                missed.push(format!(
                    "{:?} in {:?}",
                    item.name,
                    crates.item(container).name
                ));
            }
        }
    }
    missed
}

/// The public items that are written in this one, and those of its own `impl` blocks.
fn contents(crates: &Crates, container: Place) -> Vec<Id> {
    let item = |id| crates.item(Place { id, ..container });
    let (mut ids, implementations) = match &crates.item(container).inner {
        ItemEnum::Module(module) => {
            let public = |id: &Id| item(*id).visibility == Visibility::Public;
            (
                module.items.iter().copied().filter(public).collect(),
                &[][..],
            )
        }
        other => members(other),
    };
    for &id in implementations {
        if let ItemEnum::Impl(implementation) = &item(id).inner
            && implementation.trait_.is_none()
            && item(id).crate_id == 0
        {
            ids.extend(&implementation.items);
        }
    }
    ids
}

fn has_name_of_another(crates: &Crates, found: &BTreeMap<Place, Found>, place: Place) -> bool {
    let name = &crates.item(place).name;
    found.keys().any(|&other| crates.item(other).name == *name)
}
