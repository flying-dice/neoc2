//! Runs the features of the module bindgen from outside, as a developer would run it.

mod common;

use std::{fs, path::PathBuf, process::Output};

use cucumber::{World as _, gherkin::Step, given, then, when, writer::Stats as _};
use tempfile::TempDir;

use common::{LUAU_VM, ask, compile};

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../requirements/features");

#[derive(Debug, cucumber::World)]
#[world(init = Self::new)]
struct World {
    dir: TempDir,
    /// For rustc, to find the crates that have another name for others.
    renamed: Vec<String>,
    output: Option<Output>,
}

impl World {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
            renamed: Vec::new(),
            output: None,
        }
    }

    fn source(&self, name: &str) -> PathBuf {
        self.dir.path().join(name).with_extension("rs")
    }

    fn library(&self, name: &str) -> PathBuf {
        self.dir.path().join(format!("lib{name}.rlib"))
    }

    fn compile(&self, name: &str, step: &Step, arguments: &[String]) {
        fs::write(
            self.source(name),
            step.docstring().expect("the step has no text"),
        )
        .unwrap();
        compile(&self.source(name), self.dir.path(), arguments);
    }

    fn ask(&mut self, name: &str, more: &[String]) {
        let folder = format!("-L{}", self.dir.path().display());
        self.output = Some(ask(name, &[&[folder], more].concat()));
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
    world.compile(&name, step, &world.renamed);
}

#[given(regex = r"^a Rust crate `(\w+)` of edition ([0-9]+) containing:$")]
fn a_crate_of_edition(world: &mut World, name: String, edition: u32, step: &Step) {
    world.compile(&name, step, &[format!("--edition={edition}")]);
}

#[given(regex = r"^a Rust crate `(\w+)`, which `\w+` calls `(\w+)`, containing:$")]
fn a_renamed_crate(world: &mut World, name: String, renamed: String, step: &Step) {
    let its_own = [
        format!("--crate-name={name}"),
        format!("-Cmetadata={renamed}"),
        format!("-Cextra-filename=-{renamed}"),
    ];
    world.compile(&name, step, &its_own);
    let library = world.library(&format!("{name}-{renamed}"));
    world
        .renamed
        .push(format!("--extern={renamed}={}", library.display()));
}

#[given(regex = r"^the compiled `(\w+)` is lost$")]
fn a_lost_library(world: &mut World, name: String) {
    fs::remove_file(world.library(&name)).unwrap();
}

#[given(regex = r"^`(\w+)` is only checked, and not built$")]
fn a_checked_crate(world: &mut World, name: String) {
    a_lost_library(world, name.clone());
    compile(
        &world.source(&name),
        world.dir.path(),
        &["--emit=metadata".to_owned()],
    );
}

#[when(regex = "^I ask for the report of `([^`]+)`$")]
fn ask_for_the_report(world: &mut World, name: String) {
    world.ask(&name, &LUAU_VM);
}

#[when(regex = "^I ask for the report of `([^`]+)` with the argument `(.+)`$")]
fn ask_with_an_argument(world: &mut World, name: String, argument: String) {
    world.ask(&name, &[&LUAU_VM[..], &[argument]].concat());
}

#[when(regex = "^I ask for the report of `([^`]+)` without `luau-vm`$")]
fn ask_without_luau_vm(world: &mut World, name: String) {
    world.ask(&name, &[]);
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
