//! Only what `requirements/features` cannot show from outside.

use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use rustdoc_types::{Id, Item, ItemEnum};
use tempfile::TempDir;

use crate::{
    crates::{Crates, Place},
    decide,
    plan::{Answer, Binding, ErrorCode, Gives, Offer, Plan, Takes},
    public::{Found, is_public, members, public_items},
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
        "a rule has changed: ACCEPT=1 writes the new answers to sample.md, to review them in git"
    );
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    let dir = TempDir::new().unwrap();
    let mut files = describe_sample(dir.path());
    let report = |files: &[PathBuf]| decide::plan(&Crates::read(files).unwrap()).to_string();
    let expected = report(&files);
    // The first file is the crate to make a module of. The order of the others says nothing.
    for _ in 1..files.len() {
        assert_eq!(report(&files), expected);
        files[1..].rotate_left(1);
    }
    files[1..].reverse();
    assert_eq!(report(&files), expected);
}

#[test]
fn every_public_item_of_the_sample_has_an_answer() {
    assert_eq!(without_answer(&sample()), <[String; 0]>::default());
}

/// The rules only read signatures. Here rustc says whether what a script has would fit.
#[test]
fn rustc_accepts_the_offered_functions_of_the_sample() {
    let dir = TempDir::new().unwrap();
    let crates = Crates::read(&describe_sample(dir.path())).unwrap();
    let mut arguments = DEPENDENCIES.to_vec();
    arguments.push("--extern=sample=libsample.rmeta");
    compile_calls(&decide::plan(&crates), dir.path(), &arguments);
}

/// Also lets rustc judge the offered functions of std. Takes half a minute, 1.3 GB of memory and the component `rust-src`.
#[test]
#[ignore = "describes all of std, which is slow"]
fn every_public_item_of_std_has_an_answer() {
    let [core, alloc, std] = describe_std();
    for files in [vec![&core], vec![&alloc, &core], vec![&std, &core, &alloc]] {
        let crates = Crates::read(&files).unwrap();
        assert_eq!(without_answer(&crates), <[String; 0]>::default());
        let plan = decide::plan(&crates);
        let report = plan.to_string();
        assert_eq!(
            report,
            decide::plan(&Crates::read(&files).unwrap()).to_string()
        );
        if files[0] == &std {
            let dir = TempDir::new().unwrap();
            compile_calls(&plan, dir.path(), &[]);
        }
        fs::write(files[0].with_extension("md"), report).unwrap();
        println!("{}", files[0].with_extension("md").display());
    }
}

fn sample() -> Crates {
    let dir = TempDir::new().unwrap();
    Crates::read(&describe_sample(dir.path())).unwrap()
}

/// What the sample needs to find the crates that it uses.
const DEPENDENCIES: [&str; 7] = [
    "-Lold",
    "-Lnew",
    "-L.",
    "--extern=base=libbase.rmeta",
    "--extern=hashbrown=libhashbrown.rmeta",
    "--extern=old=old/libprices.rmeta",
    "--extern=new=new/libprices.rmeta",
];

/// Compiles the sample and the crates below it, and gives their descriptions, the sample's first.
fn describe_sample(dir: &Path) -> [PathBuf; 6] {
    /// The file is built as the crate `name`, into `folder`.
    struct Build {
        file: &'static str,
        name: &'static str,
        folder: &'static str,
        arguments: &'static [&'static str],
    }
    let simple = |name, arguments| Build {
        file: name,
        name,
        folder: ".",
        arguments,
    };
    let version = |folder, arguments| Build {
        folder,
        ..simple("prices", arguments)
    };
    // A crate comes after those it uses, so the sample is the last.
    let builds = [
        simple("lower", &[]),
        simple("base", &["--extern=lower=liblower.rmeta"]),
        version("old", &["-Cmetadata=old"]),
        version("new", &["--cfg=new", "-Cmetadata=new"]),
        Build {
            name: "hashbrown",
            ..simple("prices", &[])
        },
        simple("sample", &DEPENDENCIES),
    ];
    let mut files = builds.map(|build| {
        let Build {
            file,
            name,
            folder,
            arguments,
        } = build;
        let compile = |program: &str, output: &[&str]| {
            run(compiler(program, dir, &source(file))
                .args(["--crate-name", name, "--out-dir", folder])
                .args(["--cap-lints", "allow"])
                .args(output)
                .args(arguments));
        };
        compile("rustc", &["--emit", "metadata"]);
        compile(
            "rustdoc",
            &[
                "-Zunstable-options",
                "--output-format",
                "json",
                "--document-private-items",
            ],
        );
        dir.join(folder).join(name).with_extension("json")
    });
    files.reverse();
    files
}

fn source(name: &str) -> PathBuf {
    Path::new(SAMPLE).join(name).with_extension("rs")
}

fn compiler(program: &str, dir: &Path, source: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .args(["--edition", "2024", "--crate-type", "lib"])
        .arg(source)
        .current_dir(dir)
        .env("RUSTC_BOOTSTRAP", "1");
    command
}

/// Fails if rustc refuses one of the offered functions with arguments that live for one call. Those
/// where the caller chooses a type are left out.
fn compile_calls(plan: &Plan, dir: &Path, arguments: &[&str]) {
    let mut calls = String::new();
    for item in &plan.items {
        let Answer::Offered(Offer::Function(binding)) = &item.answer else {
            continue;
        };
        for location in [&item.location].into_iter().chain(&item.also) {
            if let Some(call) = call(&location.in_rust(), binding) {
                let condition = location.only_on.join(", ");
                calls += &format!("#[cfg(all({condition}))] const _: () = {{ {call} }};\n");
            }
        }
    }
    assert!(!calls.is_empty());
    let source = dir.join("calls.rs");
    fs::write(&source, calls).unwrap();
    // Without `--cap-lints`, because an ambiguous path is only a lint.
    run(compiler("rustc", dir, &source)
        .args(["--emit", "metadata", "-Awarnings"])
        .args(arguments));
}

/// `None` where the caller chooses a type, which this test cannot.
fn call(path: &str, binding: &Binding) -> Option<String> {
    let mut parameters = Vec::new();
    let mut arguments = Vec::new();
    for (index, takes) in binding.parameters.iter().enumerate() {
        let of = match takes {
            Takes::Number(name) => name,
            Takes::Text(_) => "&str",
            Takes::Open(_) => return None,
        };
        parameters.push(format!("a{index}: {of}"));
        arguments.push(format!("a{index}"));
    }
    let result = match &binding.result {
        Gives::BorrowedText(_) => "&str".to_owned(),
        result => result.to_string(),
    };
    let call = format!("{path}({})", arguments.join(", "));
    let match_result = |use_kind| {
        format!(
            "match {call} {{ \
             Ok(value) => {{ let _: {result} = value; }} \
             Err(mut error) => {{ let _: &dyn std::error::Error = &error; {use_kind} }} }}"
        )
    };
    let body = match binding.error {
        None => format!("let _: {result} = {call};"),
        Some(ErrorCode::Fixed(_)) => match_result(""),
        Some(ErrorCode::Kind) => match_result("format!(\"{:?}\", error.kind());"),
    };
    Some(format!("fn call({}) {{ {body} }}", parameters.join(", ")))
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
            .arg("--document-private-items")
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
    let paths: Vec<String> = found
        .values()
        .flat_map(|found| found.routes.iter().map(|route| route.location().path))
        .collect();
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
                ItemEnum::ExternCrate { name, rename } => crates
                    .imported(container.krate, name, rename.as_deref())
                    .unwrap_or(place),
                ItemEnum::Primitive(primitive) => crates.primitive(&primitive.name).unwrap(),
                _ => place,
            };
            let is_in_hidden_module = !public.contains(&container);
            // The file of the crate that adds it may have it too, and then that one is found.
            let is_from_another = item.crate_id != 0 && {
                let names = [container, target].map(|place| crates.item(place).name.as_deref());
                let end = format!("::{}", names.map(Option::unwrap_or_default).join("::"));
                paths.iter().any(|path| format!("::{path}").ends_with(&end))
            };
            if !found.contains_key(&target)
                && !is_from_another
                && !(is_in_hidden_module && can_be_hidden_by_another(crates, &found, target))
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

/// The public items that are written in this one, and those of its `impl` blocks, whichever crate
/// has them.
fn contents(crates: &Crates, container: Place) -> Vec<Id> {
    let item = |id| crates.item(Place { id, ..container });
    let (mut ids, implementations) = match &crates.item(container).inner {
        ItemEnum::Module(module) => (module.items.clone(), &[][..]),
        other => members(other),
    };
    for &id in implementations {
        if let ItemEnum::Impl(implementation) = &item(id).inner
            && implementation.trait_.is_none()
        {
            ids.extend(&implementation.items);
        }
    }
    ids.retain(|&id| is_public(item(id)) && !is_nameless(item(id)));
    ids
}

fn is_nameless(item: &Item) -> bool {
    matches!(&item.inner, ItemEnum::Use(reexport) if reexport.name == "_")
}

/// Whether an item can be hidden by another one. This only compares names, not modules, so an item
/// that was missed is not noticed if any other public item has its name.
fn can_be_hidden_by_another(crates: &Crates, found: &BTreeMap<Place, Found>, place: Place) -> bool {
    let name = &crates.item(place).name;
    found.keys().any(|&other| crates.item(other).name == *name)
}
