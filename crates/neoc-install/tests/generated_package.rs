//! Installs the package that `native-release` has staged of `orchard`, from a GitHub of its own, with the programs that
//! users run, and calls its functions.
//!
//! `NATIVE_RELEASE` is the folder of a staged release. Without it, the test records and stages what cargo builds here.
//! `NATIVE_EVIDENCE` is a file for what passed, which it writes also when a step fails.
//!
//! Limit: an installation only downloads the module for its own system, so only that one is tried and tampered with.
//!
//! It also installs `neoc-module`'s example `hive`, a package that is written by hand, with what cargo builds here.

#[path = "features/github.rs"]
#[allow(dead_code, reason = "the scenarios use all of it")]
mod github;

use std::{
    collections::BTreeMap,
    env::{
        self,
        consts::{DLL_PREFIX, DLL_SUFFIX, EXE_SUFFIX},
    },
    fs,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    process::{Command, Output},
};

use native_release::{Outcome, Record, Results, THIS, asset, record, stage};
use tempfile::TempDir;

use github::GitHub;

/// `target`, where cargo puts its `tmp`.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");
const ORCHARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../orchard-native");
const REPOSITORY: &str = "example/orchard";
const TAG: &str = "v1.0.0";
/// What an installation takes from the archive of the repository.
const PACKAGE: [&str; 3] = ["init.luau", "native.luau", "loom.config.luau"];
const INSTALLED: &str = "neoc_packages/github.com/example/orchard@v1.0.0/orchard";

/// Has a call for what only some systems have. Each system has the type of all of them.
const SCRIPT: &str = r#"--!strict
local orchard = require("@orchard")
local greeting: string = orchard.greeting("Ann")
print(greeting)
local name: string, loud: string, is_empty: boolean, words: {string} = orchard.sorted_fruit("ripe pear")
print(`{name} {loud} {is_empty} {#words}`)
print(select(2, pcall(function(): string? return orchard.drive_of("c:pears") end)))
print(select(2, pcall(function(): string return orchard.graft("pear") end)))
print(select(2, pcall(function(): number return orchard.pond.frogs() end)))
"#;
const WRONG_SCRIPT: &str = r#"--!strict
local number: number = require("@orchard").greeting("Ann")
print(number)
"#;

#[test]
fn the_generated_package_installs_and_runs() {
    let mut results = Results {
        system: THIS.to_owned(),
        ..Results::default()
    };
    let tried = panic::catch_unwind(AssertUnwindSafe(|| try_package(&mut results)));
    if let Some(file) = env::var_os("NATIVE_EVIDENCE") {
        let file = PathBuf::from(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, serde_json::to_vec_pretty(&results).unwrap()).unwrap();
    }
    if let Err(failure) = tried {
        panic::resume_unwind(failure);
    }
}

/// Its `async fn`s have futures that are not `Send`.
const HIVE_SCRIPT: &str = r#"
local hive = require("@hive").open("clover")
print(hive:gather(2))
hive:close()
local native = require("./neoc_packages/github.com/example/hive@v1.0.0/hive/native")
print(native.opened(), native.closed(), native.unfinished(), native.strays())
"#;

#[test]
fn the_hive_package_installs_and_runs() {
    build_programs();
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args(["build", "--package", "neoc-module", "--example", "hive"]);
    cargo.args(["--target-dir", TARGET]);
    let status = cargo.current_dir(env!("CARGO_MANIFEST_DIR")).status();
    assert!(status.unwrap().success(), "the example did not build");
    let library = format!("debug/examples/{DLL_PREFIX}hive{DLL_SUFFIX}");
    let library = fs::read(Path::new(TARGET).join(library)).unwrap();

    let repository = "example/hive";
    let manifest = format!(
        "return {{ package = {{ name = \"hive\" }}, native = {{ systems = {{ \"{THIS}\" }} }} }}"
    );
    let files = [
        (
            "init.luau",
            include_str!("../../neoc-module/examples/hive.luau"),
        ),
        (
            "native.luau",
            include_str!("../../neoc-module/examples/hive-native.luau"),
        ),
        ("loom.config.luau", &manifest),
    ];
    let github = GitHub::start();
    github.release(
        repository,
        TAG,
        &files.map(|(name, text)| (name.to_owned(), text.to_owned())),
    );
    github.add_assets(repository, TAG, &[(asset(THIS), library)], <[u8]>::to_vec);

    let project = project();
    let output = neoc(&github, project.path(), &["install", repository]);
    assert!(output.status.success(), "{output:?}");
    fs::write(project.path().join("main.luau"), HIVE_SCRIPT).unwrap();
    let output = neoc(&github, project.path(), &["--allow", "hive", "main.luau"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines, ["clover load 1 in hive 1", "1\t1\t0\t0"]);
}

/// Each step counts as failed until it is through. What compiled and linked a staged release says that itself.
fn try_package(results: &mut Results) {
    let staged = env::var_os("NATIVE_RELEASE").map(PathBuf::from);
    results.source = staged.as_deref().map_or("local".to_owned(), source_of);
    if let Some(release) = &staged {
        // Its build says why, and there is nothing to install.
        let has_library = release.join(asset(THIS)).exists();
        assert!(has_library, "the release has no native module for {THIS}");
    }
    results.install = Outcome::Failed;
    build_programs();
    let local = TempDir::new().unwrap();
    let release = staged.unwrap_or_else(|| {
        let release = stage_of_this_build(local.path(), &results.source);
        (results.compile, results.link) = (Outcome::Passed, Outcome::Passed);
        release
    });
    let library = fs::read(release.join(asset(THIS))).unwrap();
    let github = serve(&release);

    let project = project();
    install(&github, project.path(), &library);
    results.install = Outcome::Passed;

    results.check = Outcome::Failed;
    check(project.path());
    results.check = Outcome::Passed;

    results.run = Outcome::Failed;
    run(&github, project.path());
    results.run = Outcome::Passed;
}

/// An empty one.
fn project() -> TempDir {
    let project = TempDir::new().unwrap();
    // Or else `neoc` could take a project around the folder for this one.
    let manifest = "return { package = { name = \"app\" } }\n";
    fs::write(project.path().join("loom.config.luau"), manifest).unwrap();
    project
}

/// Of the records of a staged release, which all have the same.
fn source_of(release: &Path) -> String {
    let files = fs::read_dir(release).unwrap();
    let mut files = files.map(|file| file.unwrap().path());
    let record = files.find(|file| file.extension().is_some_and(|of| of == "json"));
    let record = fs::read(record.expect("the release has no record")).unwrap();
    serde_json::from_slice::<Record>(&record).unwrap().source
}

fn build_programs() {
    let mut cargo = Command::new(env!("CARGO"));
    cargo.arg("build");
    for package in ["neoc-cli", "neoc-install", "luau-analyze"] {
        cargo.args(["--package", package]);
    }
    cargo.args(["--bins", "--target-dir", TARGET]);
    let status = cargo.current_dir(env!("CARGO_MANIFEST_DIR")).status();
    assert!(status.unwrap().success(), "the programs did not build");
}

/// Only has this system.
fn stage_of_this_build(folder: &Path, source: &str) -> PathBuf {
    let (package, assets) = (Path::new(ORCHARD), folder.join("assets"));
    record(package, source, &assets, &["--target-dir", TARGET]).unwrap();
    let release = folder.join("release");
    stage(package, &assets, source, &release, true).unwrap();
    release
}

fn serve(release: &Path) -> GitHub {
    let github = GitHub::start();
    let files = PACKAGE.map(|name| {
        let text = fs::read_to_string(release.join(name)).unwrap();
        (name.to_owned(), text)
    });
    github.release(REPOSITORY, TAG, &files);
    for entry in fs::read_dir(release).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let content = fs::read(entry.path()).unwrap();
        github.serve(&asset_path(&name), content);
    }
    github
}

fn asset_path(name: &str) -> String {
    format!("/{REPOSITORY}/releases/download/{TAG}/{name}")
}

fn program(name: &str, project: &Path, arguments: &[&str]) -> Command {
    let program = Path::new(TARGET).join(format!("debug/{name}{EXE_SUFFIX}"));
    let mut command = Command::new(program);
    command.args(arguments).current_dir(project);
    command
}

fn neoc(github: &GitHub, project: &Path, arguments: &[&str]) -> Output {
    let mut command = program("neoc", project, arguments);
    command.env("NEOC_GITHUB_URL", &github.url);
    command.output().unwrap()
}

/// Also: somebody else gets the same from the lock file, and nothing from an asset that has changed.
fn install(github: &GitHub, project: &Path, library: &[u8]) {
    let installed = format!("{INSTALLED}/native{DLL_SUFFIX}");
    let output = neoc(github, project, &["install", REPOSITORY]);
    assert!(output.status.success(), "{output:?}");
    assert!(fs::read(project.join(&installed)).unwrap() == library);

    let clean_copy = || {
        let copy = TempDir::new().unwrap();
        for file in ["loom.config.luau", "neoc.lock", ".luaurc"] {
            fs::copy(project.join(file), copy.path().join(file)).unwrap();
        }
        copy
    };
    let locked = clean_copy();
    let output = neoc(github, locked.path(), &["install", "--locked"]);
    assert!(output.status.success(), "{output:?}");
    assert!(fs::read(locked.path().join(&installed)).unwrap() == library);

    let path = asset_path(&asset(THIS));
    github.serve(&path, [library, b"changed"].concat());
    let tampered = clean_copy();
    let before = files_in(tampered.path());
    let output = neoc(github, tampered.path(), &["install"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{output:?}");
    assert!(stderr.contains("is not what it should be"), "{stderr}");
    assert_eq!(files_in(tampered.path()), before);
    github.serve(&path, library.to_vec());
}

/// All files and folders, with the contents of the files.
fn files_in(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_in(&path));
            files.insert(path, Vec::new());
        } else {
            let content = fs::read(&path).unwrap();
            files.insert(path, content);
        }
    }
    files
}

/// The checker knows the types of the package, so it also finds a mistake.
fn check(project: &Path) {
    let analyze = |file: &str, script: &str| {
        fs::write(project.join(file), script).unwrap();
        program("luau-analyze", project, &[file]).output().unwrap()
    };
    let output = analyze("main.luau", SCRIPT);
    assert!(output.status.success(), "{output:?}");
    // Not only any failure: the checker also fails when it cannot do its work.
    let output = analyze("wrong.luau", WRONG_SCRIPT);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let printed = [output.stdout, output.stderr].concat();
    let printed = String::from_utf8_lossy(&printed);
    for expected in ["wrong.luau(2,", "TypeError", "string", "number"] {
        assert!(printed.contains(expected), "{printed}");
    }
}

fn run(github: &GitHub, project: &Path) {
    let output = neoc(github, project, &["--allow", "orchard", "main.luau"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let only_on = |systems| format!("scripts only get it on {systems}");
    let expected = [
        "Hello, Ann!".to_owned(),
        "ripe pear RIPE PEAR false 2".to_owned(),
        if cfg!(windows) {
            "C".to_owned()
        } else {
            format!("drive_of: {}", only_on("windows"))
        },
        if cfg!(unix) {
            "pear, grafted".to_owned()
        } else {
            format!("graft: {}", only_on("linux and macos"))
        },
        if cfg!(target_os = "linux") {
            "7".to_owned()
        } else {
            format!("frogs: {}", only_on("linux"))
        },
    ];
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), expected.len(), "{stdout}");
    for (line, expected) in lines.iter().zip(&expected) {
        assert!(line.ends_with(expected.as_str()), "{stdout}");
    }
}
