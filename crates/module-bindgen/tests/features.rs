//! Runs the features of the module bindgen from outside, as a developer would run it.

use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output},
};

use cucumber::{World as _, gherkin::Step, given, then, when, writer::Stats as _};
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
        let mut description = serde_json::from_slice(&fs::read(&json).unwrap()).unwrap();
        change(&mut description);
        fs::write(json, description.to_string()).unwrap();
    }

    fn output(&self) -> &Output {
        self.output.as_ref().expect("nothing was run")
    }

    fn report(&self) -> String {
        assert!(self.output().status.success(), "{self:?}");
        String::from_utf8(self.output().stdout.clone()).unwrap()
    }
}

#[given(regex = "^a Rust crate `(.+)` containing:$")]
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

#[given(regex = "^the compiled `(.+)` is lost$")]
fn a_lost_library(world: &mut World, name: String) {
    let library = world.dir.path().join(format!("lib{name}.rmeta"));
    fs::remove_file(library).unwrap();
}

#[given(regex = "^rustdoc's file for `(.+)` has format version ([0-9]+)$")]
fn a_format_version(world: &mut World, name: String, version: u32) {
    world.change_json(&name, |description| {
        description["format_version"] = version.into();
    });
}

#[given(regex = "^rustdoc's file for `(.+)` has lost the description of `(.+)`$")]
fn a_lost_description(world: &mut World, name: String, lost: String) {
    world.change_json(&name, |description| {
        let index = description["index"].as_object_mut().unwrap();
        let before = index.len();
        index.retain(|_, item| item["name"] != lost.as_str());
        assert!(index.len() < before, "there is no `{lost}`");
    });
}

#[given(regex = "^rustdoc's file for `(.+)` calls `(.+)` `(.+)`$")]
fn a_wrong_name(world: &mut World, name: String, item: String, wrong: String) {
    world.change_json(&name, |description| {
        let [name, wrong] = [item, wrong].map(|name| Value::from(name).to_string());
        let before = description.to_string();
        assert!(before.contains(&name), "there is no such item");
        *description = serde_json::from_str(&before.replace(&name, &wrong)).unwrap();
    });
}

#[when(regex = "^I ask for the report of `([^`]+)`$")]
fn ask_for_the_report(world: &mut World, name: String) {
    world.ask(&[world.json(&name)]);
}

#[when(regex = "^I ask for the report of `(.+)` with another file of `(.+)`$")]
fn ask_with_another_file(world: &mut World, name: String, other: String) {
    let copy = world.json(&format!("copy_of_{other}"));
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
}

fn main() {
    let run = World::cucumber()
        .fail_on_skipped()
        // `crates/neoc-cli/tests/features.rs` runs the other scenarios.
        .filter_run(FEATURES, |feature, _, scenario| {
            let has_tag = |tag| feature.tags.iter().chain(&scenario.tags).any(|t| t == tag);
            has_tag("module-bindgen") && !has_tag("next")
        });
    let result = futures::executor::block_on(run);
    assert!(!result.execution_has_failed(), "the spec is not met");
    assert!(result.passed_steps() > 0, "no scenario ran");
}
