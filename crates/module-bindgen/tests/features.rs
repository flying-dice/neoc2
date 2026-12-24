//! Runs the features of the module bindgen from outside, as a developer would run it.

mod common;

use std::{
    env, fs,
    path::PathBuf,
    process::{Command, Output},
};

use cucumber::{World as _, gherkin::Step, given, then, when, writer::Stats as _};
use tempfile::TempDir;

use common::{LUAU_VM, ask, compile};

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// The packages of all scenarios are built here, so that Luau is built only once.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/packages");

#[derive(Debug, cucumber::World)]
#[world(init = Self::new)]
struct World {
    dir: TempDir,
    /// For rustc, to find the crates that have another name for others.
    renamed: Vec<String>,
    /// Another rustc than ours.
    rustc: Option<PathBuf>,
    output: Option<Output>,
}

impl World {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
            renamed: Vec::new(),
            rustc: None,
            output: None,
        }
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.dir.path().join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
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

fn manifest(name: &str) -> String {
    format!("[package]\nname = '{name}'\nversion = '0.1.0'\nedition = '2024'\n")
}

#[given(regex = r"^a package that uses `(\w+)` and `luau-vm`$")]
fn a_package(world: &mut World, name: String) {
    a_package_with_another_name(world, name.clone(), name);
}

#[given(regex = r"^a package that uses `(\w+)` as `(\w+)`, and `luau-vm`$")]
fn a_package_with_another_name(world: &mut World, name: String, renamed: String) {
    let library = format!("{}[lib]\npath = '../{name}.rs'\n", manifest(&name));
    world.write("used/Cargo.toml", &library);
    let uses = format!(
        "[workspace]\n{}[dependencies]\n\
         {renamed} = {{ package = '{name}', path = '../used' }}\n\
         luau-vm = {{ path = '{REPOSITORY}/crates/luau-vm' }}\n",
        manifest("uses")
    );
    world.write("package/Cargo.toml", &uses);
    world.write("package/src/lib.rs", "");
    // With the same versions, cargo has nothing to download.
    let versions = fs::read_to_string(format!("{REPOSITORY}/Cargo.lock")).unwrap();
    world.write("package/Cargo.lock", &versions);
}

#[given("the package itself does not compile")]
fn a_broken_package(world: &mut World) {
    world.write("package/src/lib.rs", "mod bindings;");
}

#[given("a workspace without a package of its own")]
fn a_workspace(world: &mut World) {
    world.write("package/Cargo.toml", "[workspace]\nmembers = ['member']\n");
    world.write("package/member/Cargo.toml", &manifest("member"));
    world.write("package/member/src/lib.rs", "");
}

#[given("an empty folder")]
fn an_empty_folder(world: &mut World) {
    fs::create_dir(world.dir.path().join("package")).unwrap();
}

#[given(regex = "^its rustc is `(.+)`$")]
fn another_rustc(world: &mut World, version: String) {
    let program = format!("other-rustc{}", env::consts::EXE_SUFFIX);
    let program = world.dir.path().join(program);
    let source = format!("fn main() {{ println!({version:?}) }}");
    world.write("rustc.rs", &source);
    let mut rustc = Command::new("rustc");
    rustc.arg(world.source("rustc")).arg("-o").arg(&program);
    assert!(rustc.status().unwrap().success());
    world.rustc = Some(program);
}

/// Nothing says where rustc's libraries are, as in a shell. Cargo and rustup have told it to this test.
#[when(regex = "^I run `module-bindgen (.+)` in this folder$")]
fn run_in_the_package(world: &mut World, crate_name: String) {
    let sysroot = Command::new("rustc")
        .arg("--print=sysroot")
        .output()
        .unwrap();
    let sysroot = PathBuf::from(str::from_utf8(&sysroot.stdout).unwrap().trim());
    let programs = sysroot.join("bin");
    let mut program = Command::new(env!("CARGO_BIN_EXE_module-bindgen"));
    for variable in ["PATH", "LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"] {
        let folders = env::var_os(variable).unwrap_or_default();
        let others = env::split_paths(&folders).filter(|folder| !folder.starts_with(&sysroot));
        program.env(variable, env::join_paths(others).unwrap());
    }
    program
        .arg(crate_name)
        .current_dir(world.dir.path().join("package"))
        .env("CARGO", programs.join("cargo"))
        .env(
            "RUSTC",
            world.rustc.clone().unwrap_or(programs.join("rustc")),
        )
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TARGET_DIR", TARGET);
    world.output = Some(program.output().unwrap());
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
        .filter_run(
            format!("{REPOSITORY}/requirements/features"),
            |feature, rule, scenario| {
                let rule = rule.iter().flat_map(|rule| &rule.tags);
                let tags: Vec<_> = rule.chain(&feature.tags).chain(&scenario.tags).collect();
                let has_tag = |tag| tags.iter().any(|other| *other == tag);
                has_tag("module-bindgen") && !has_tag("next")
            },
        );
    let result = futures::executor::block_on(run);
    assert!(!result.execution_has_failed(), "the spec is not met");
    assert!(result.passed_steps() > 0, "no scenario ran");
}
