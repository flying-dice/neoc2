//! Runs the features of the module bindgen from outside, as a developer would run it.

use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output},
};

use cucumber::{World as _, gherkin::Step, given, then, when, writer::Stats as _};
use serde::Deserialize as _;
use serde_json::Value;
use tempfile::TempDir;

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../requirements/features");

#[derive(Debug, cucumber::World)]
#[world(init = Self::new)]
struct World {
    dir: TempDir,
    output: Option<Output>,
}

impl World {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
            output: None,
        }
    }

    /// Where rustdoc writes what it knows about a crate.
    fn json(&self, name: &str) -> PathBuf {
        self.dir.path().join(name).with_extension("json")
    }

    /// Asks for the report of the crate that the first of these files describes.
    fn ask(&mut self, files: &[PathBuf]) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_module-bindgen"));
        command.args(files);
        command.args(["--", "-L"]).arg(self.dir.path());
        self.output = Some(command.output().unwrap());
    }

    fn change_json(&self, name: &str, change: impl FnOnce(&mut Value)) {
        let json = self.json(name);
        let text = fs::read(&json).unwrap();
        // The bindgen reads them so too: their types can be nested deeper than `from_slice` allows.
        let mut reader = serde_json::Deserializer::from_slice(&text);
        reader.disable_recursion_limit();
        let reader = serde_stacker::Deserializer::new(&mut reader);
        let mut description = Value::deserialize(reader).unwrap();
        change(&mut description);
        fs::write(json, description.to_string()).unwrap();
    }

    fn output(&self) -> &Output {
        self.output.as_ref().expect("nothing was run")
    }

    fn report(&self) -> &str {
        assert!(self.output().status.success(), "{self:?}");
        str::from_utf8(&self.output().stdout).unwrap()
    }
}

// The name gets into the paths of files, so it can only be a name.
#[given(regex = r"^a Rust crate `(\w+)` containing:$")]
fn a_crate(world: &mut World, name: String, step: &Step) {
    let source = world.dir.path().join(&name).with_extension("rs");
    fs::write(&source, step.docstring().expect("the step has no text")).unwrap();
    let run = |program: &str, output: &[&str]| {
        let status = Command::new(program)
            .args(["--edition=2024", "--crate-type=lib"])
            .args(output)
            .arg("--out-dir")
            .arg(world.dir.path())
            .arg(&source)
            .env("RUSTC_BOOTSTRAP", "1")
            .status()
            .unwrap();
        assert!(status.success(), "{program} failed");
    };
    run("rustc", &["--emit=metadata"]);
    let json = ["-Zunstable-options", "--output-format", "json"];
    run("rustdoc", &json);
}

#[given(regex = r"^the compiled `(\w+)` is lost$")]
fn a_lost_library(world: &mut World, name: String) {
    let library = world.dir.path().join(format!("lib{name}.rmeta"));
    fs::remove_file(library).unwrap();
}

#[given(regex = r"^rustdoc's file for `(\w+)` has format version ([0-9]+)$")]
fn a_format_version(world: &mut World, name: String, version: u32) {
    world.change_json(&name, |description| {
        description["format_version"] = version.into();
    });
}

/// The id of the only item that has this name.
fn id_of(description: &Value, name: &str) -> String {
    let items = description["index"].as_object().unwrap().iter();
    let ids: Vec<&String> = items
        .filter(|(_, item)| item["name"] == name)
        .map(|(id, _)| id)
        .collect();
    let [id] = ids[..] else {
        panic!("{} items are called `{name}`", ids.len());
    };
    id.clone()
}

#[given(regex = r"^rustdoc's file for `(\w+)` has lost the description of `(\w+)`$")]
fn a_lost_description(world: &mut World, name: String, lost: String) {
    world.change_json(&name, |description| {
        let id = id_of(description, &lost);
        description["index"].as_object_mut().unwrap().remove(&id);
    });
}

#[given(regex = r"^rustdoc's file for `(\w+)` calls `(\w+)` `(.+)`$")]
fn a_wrong_name(world: &mut World, name: String, item: String, wrong: String) {
    world.change_json(&name, |description| {
        let id = id_of(description, &item);
        description["index"][&id]["name"] = wrong.into();
    });
}

#[when(regex = r"^I ask for the report of `(\w+)`$")]
fn ask_for_the_report(world: &mut World, name: String) {
    world.ask(&[world.json(&name)]);
}

#[when(regex = r"^I ask for the report of `(\w+)` with another file of `(\w+)`$")]
fn ask_with_another_file(world: &mut World, name: String, other: String) {
    let folder = world.dir.path().join("another");
    fs::create_dir_all(&folder).unwrap();
    let copy = folder.join(&other).with_extension("json");
    fs::copy(world.json(&other), &copy).unwrap();
    world.ask(&[world.json(&name), copy]);
}

#[then(regex = "^the report has the line \"(.+)\"$")]
fn the_report_has_the_line(world: &mut World, line: String) {
    let report = world.report();
    assert!(report.lines().any(|other| other == line), "{report}");
}

#[then("the report lists only:")]
fn the_report_lists_only(world: &mut World, step: &Step) {
    let report = world.report();
    let listed = report.lines().filter(|line| line.starts_with("- "));
    let expected = step.docstring().expect("the step has no text").lines();
    let expected = expected.filter(|line| !line.is_empty());
    assert_eq!(listed.collect::<Vec<_>>(), expected.collect::<Vec<_>>());
}

#[then(regex = "^it fails with \"(.+)\"$")]
fn it_fails_with(world: &mut World, error: String) {
    assert_eq!(world.output().status.code(), Some(1), "{world:?}");
    let stderr = String::from_utf8_lossy(&world.output().stderr);
    assert!(stderr.contains(&error), "{world:?}");
    assert_eq!(world.output().stdout, b"", "a part of a report was printed");
}

fn main() {
    let run = World::cucumber()
        .fail_on_skipped()
        // `crates/neoc-cli/tests/features.rs` runs the other scenarios.
        .filter_run(FEATURES, |feature, rule, scenario| {
            let rule = rule.iter().flat_map(|rule| &rule.tags);
            let tags: Vec<_> = rule.chain(&feature.tags).chain(&scenario.tags).collect();
            let has_tag = |tag| tags.iter().any(|other| *other == tag);
            has_tag("module-bindgen") && !has_tag("next")
        });
    let result = futures::executor::block_on(run);
    assert!(!result.execution_has_failed(), "the spec is not met");
    assert!(result.passed_steps() > 0, "no scenario ran");
}
