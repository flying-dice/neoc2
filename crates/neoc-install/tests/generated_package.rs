//! Installs the package that `native-release` has staged of `orchard`, from a GitHub of its own, with the programs that
//! users run, and calls its functions.
//!
//! `NATIVE_RELEASE` is the folder of a staged release. Without it, the test records and stages what cargo builds here.
//! `NATIVE_EVIDENCE` is a file for what passed, which it writes also when a step fails.
//!
//! It also installs the package of `orchard-picked-native`, which leaves out some of `orchard` and has its own `greeting`.
//!
//! Limit: an installation only downloads the module for its own system, so only that one is tried and tampered with.
//!
//! It also installs `neoc-module`'s example `hive`, a package that is written by hand, with what cargo builds here.

mod packages;

use std::{
    env::{self, consts::DLL_SUFFIX},
    fs,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    process::Output,
};

use native_release::{Outcome, Record, Results, THIS, asset};
use tempfile::TempDir;

use packages::{
    HIVE_LUAU, HIVE_NEEDS, HIVE_TYPES, ORCHARD, TAG, asset_path, example_library, files_in,
    github::GitHub, locked_copy, program, project, release_library, serve_release,
    stage_of_this_build,
};

const PICKED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../orchard-picked-native");
const REPOSITORY: &str = "example/orchard";
const INSTALLED: &str = "neoc_packages/github.com/example/orchard@v1.0.0/orchard";

/// Has a call for what only some systems have. Each system has the type of all of them.
const SCRIPT: &str = r#"--!strict
local orchard = require("@orchard")
local greeting: string = orchard.greeting("Ann")
print(greeting)
local name: string, loud: string, is_empty: boolean, words: {string} = orchard.sorted_fruit("ripe pear")
print(`{name} {loud} {is_empty} {#words}`)
local stone = orchard.Stone.new()
orchard.weed(stone)
orchard.weed({ "pear" })
orchard.preserve(orchard.Stone.new())
print(`{orchard.Stone.dropped()} {pcall(orchard.weed, stone)}`)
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

/// Uses what stays by both ways: through the alias, and from the installed `native` itself.
const PICKED_SCRIPT: &str = r#"--!strict
local orchard = require("@orchard")
local native = require("./neoc_packages/github.com/example/orchard@v1.0.0/orchard/native")
print(orchard.greeting("Ann"))
print(orchard.greeting("Ben"))
local basket = orchard.packed("pear")
basket:put("plum")
print(basket:count(), basket:top())
for fruit in basket do
    print(fruit)
end
local harvest = orchard.Harvest.new()
harvest:add(120)
local ripest = harvest:ripest()
assert(ripest)
print(ripest:days())
local direct = native.packed("fig")
print(direct:count(), native.first_word("ripe fig"), native.Harvest.new():ripest())
"#;

/// Finds each left-out name at run time, which the types of the package would not let a script write.
const PICKED_ABSENCES: &str = r#"
local orchard = require("@orchard")
local native = require("./neoc_packages/github.com/example/orchard@v1.0.0/orchard/native")
print(native.greeting)
for _, module in { orchard, native } do
    local basket = module.packed("pear")
    print(module.Basket.new, module.Basket.into_fruits)
    print((pcall(function() return basket:into_fruits() end)))
    print((pcall(function() for _ in module.Harvest.new() do end end)))
end
local found = 0
for name, value in orchard do
    if name == "greeting" then
        found += 1
    end
end
print(found)
"#;

/// Each line after the third one uses a name that is left out. A loop over a `Harvest` is not among them: Luau's checker
/// takes a loop over any object, also without `__iter`, so only a run says that it is an error.
const PICKED_WRONG_SCRIPT: &str = r#"--!strict
local orchard = require("@orchard")
local native = require("./neoc_packages/github.com/example/orchard@v1.0.0/orchard/native")
native.greeting("Ann")
orchard.Basket.new()
native.Basket.new()
orchard.packed("pear"):into_fruits()
orchard.Basket.into_fruits(orchard.packed("pear"))
"#;

#[test]
fn a_package_offers_what_it_chose_beside_its_own_luau() {
    build_programs();
    let local = TempDir::new().unwrap();
    let release = stage_of_this_build(Path::new(PICKED), local.path(), "local");
    let library = fs::read(release.join(asset(THIS))).unwrap();
    let github = serve(&release);
    let project = project();
    let project = project.path();
    install(&github, project, &library);

    let run = |script: &str| {
        fs::write(project.join("main.luau"), script).unwrap();
        let output = neoc(&github, project, &["--allow", "orchard", "main.luau"]);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n")
    };
    assert_eq!(
        run(PICKED_SCRIPT),
        "Welcome, Ann! You are guest 1.\nWelcome, Ben! You are guest 2.\n\
         2\tplum\npear\nplum\n120\n1\tripe\tnil\n"
    );
    assert_eq!(
        run(PICKED_ABSENCES),
        "nil\nnil\tnil\nfalse\nfalse\nnil\tnil\nfalse\nfalse\n1\n"
    );

    let analyze = |file: &str, script: &str| {
        fs::write(project.join(file), script).unwrap();
        program("luau-analyze", project, &[file]).output().unwrap()
    };
    let output = analyze("right.luau", PICKED_SCRIPT);
    assert!(output.status.success(), "{output:?}");
    let output = analyze("wrong.luau", PICKED_WRONG_SCRIPT);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let printed = [output.stdout, output.stderr].concat();
    let printed = String::from_utf8_lossy(&printed);
    let lines = printed
        .lines()
        .filter_map(|line| line.split_once("wrong.luau(")?.1.split(',').next());
    let mut lines: Vec<_> = lines.collect();
    lines.dedup();
    assert_eq!(lines, ["4", "5", "6", "7", "8"], "{printed}");
}

const HIVE: &str = "example/hive";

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
    let github = GitHub::start();
    release_hive(&github, HIVE_NEEDS);

    let project = project();
    let output = neoc(&github, project.path(), &["install", HIVE]);
    assert!(output.status.success(), "{output:?}");
    fs::write(project.path().join("main.luau"), HIVE_SCRIPT).unwrap();
    let output = neoc(&github, project.path(), &["--allow", "hive", "main.luau"]);
    assert_hive_ran(&output);
}

const NAMES_SCRIPT: &str = r#"
local fs = require("@lute/fs")
print(fs.name, fs == require("@pears"), require("@std/path").name, require("@rust/std").name)
"#;

/// `lute`, `rust` and `std` are names like any other. What a package calls `@std` itself is only for its own files.
#[test]
fn packages_can_be_lute_rust_and_std() {
    build_programs();
    let github = GitHub::start();
    let release = |repository: &str, files: &[(&str, &str)]| {
        let files = files.iter().copied();
        let files = files.map(|(name, text)| (name.to_owned(), text.to_owned()));
        github.release(repository, TAG, &files.collect::<Vec<_>>());
    };
    let files = [
        (
            "loom.config.luau",
            r#"return { package = { name = "lute" } }"#,
        ),
        ("fs.luau", r#"return { name = require("@std/path").name }"#),
        (".luaurc", r#"{ "aliases": { "std": "./std" } }"#),
        ("std/path.luau", r#"return { name = "of the package" }"#),
    ];
    release("example/lute", &files);
    let files = [("path.luau", r#"return { name = "of the project" }"#)];
    release("example/std", &files);
    // This one says its name itself, so its repository can have another.
    let files = [
        (
            "loom.config.luau",
            r#"return { package = { name = "rust" } }"#,
        ),
        ("std.luau", r#"return { name = "Rust's" }"#),
    ];
    release("example/neoc-std", &files);
    let manifest = format!(
        r#"return {{ package = {{ name = "pears", dependencies = {{ lute = {{ rev = "{TAG}", source = "https://github.com/example/lute", sourceKind = "github" }} }} }} }}"#
    );
    let files = [
        ("loom.config.luau", manifest.as_str()),
        ("init.luau", r#"return require("@lute/fs")"#),
    ];
    release("example/pears", &files);

    let project = project();
    let project = project.path();
    for repository in [
        "example/lute",
        "example/std",
        "example/neoc-std",
        "example/pears",
    ] {
        let output = neoc(&github, project, &["install", repository]);
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!stdout.contains("warning:"), "{stdout}");
    }
    fs::write(project.join("main.luau"), NAMES_SCRIPT).unwrap();
    let output = neoc(&github, project, &["main.luau"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.trim_end(),
        "of the package\ttrue\tof the project\tRust's"
    );
}

/// One installer serves both hosts, which are beside it. `tasks-host` offers `spawn` and `defer`, and `minimal-host` offers nothing.
#[test]
fn each_host_beside_the_installer_gets_what_fits_its_own_offers() {
    const REFUSAL: &str = "it needs what is not offered by this program: `defer`, `spawn`";
    build_programs();
    let github = GitHub::start();
    release_hive(&github, HIVE_NEEDS);
    let run = |host: &str, project: &Path, allowed: &str, arguments: &[&str]| {
        let mut command = program(host, project, arguments);
        command.env("NEOC_GITHUB_URL", &github.url);
        command.env("NEOC_ALLOW", allowed).output().unwrap()
    };
    let refuses = |output: &Output, reason: &str| {
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{output:?}");
        assert!(error.contains(reason), "{error}");
    };

    let project = project();
    let project = project.path();
    fs::write(project.join("main.luau"), HIVE_SCRIPT).unwrap();
    let empty = files_in(project);
    // An installation needs no permission, and one for the module does not make up for what the host lacks.
    refuses(
        &run("minimal-host", project, "hive", &["install", HIVE]),
        REFUSAL,
    );
    assert_eq!(files_in(project), empty);
    let output = run("tasks-host", project, "", &["install", HIVE]);
    assert!(output.status.success(), "{output:?}");

    // The installed packages stay, and only the host is another.
    let installed = files_in(project);
    let script = ["main.luau"];
    let denied = "permission denied for hive";
    assert_hive_ran(&run("tasks-host", project, "hive", &script));
    refuses(&run("tasks-host", project, "", &script), denied);
    refuses(&run("minimal-host", project, "hive", &script), REFUSAL);
    refuses(&run("minimal-host", project, "", &script), denied);
    refuses(
        &run("minimal-host", project, "hive", &["install", "--locked"]),
        REFUSAL,
    );
    assert_eq!(files_in(project), installed);

    fs::remove_dir_all(project.join("neoc_packages")).unwrap();
    let locked = files_in(project);
    refuses(
        &run("minimal-host", project, "hive", &["install", "--locked"]),
        REFUSAL,
    );
    assert_eq!(files_in(project), locked);
    let output = run("tasks-host", project, "", &["install", "--locked"]);
    assert!(output.status.success(), "{output:?}");
    assert_hive_ran(&run("tasks-host", project, "hive", &script));

    // To open it would be another error.
    let library = format!("neoc_packages/github.com/example/hive@v1.0.0/hive/native{DLL_SUFFIX}");
    fs::write(project.join(library), "damaged").unwrap();
    refuses(&run("minimal-host", project, "hive", &script), REFUSAL);
    refuses(&run("minimal-host", project, "", &script), denied);

    // Also for a host that has all of it, if the package cannot say so any more.
    let manifest =
        project.join("neoc_packages/github.com/example/hive@v1.0.0/hive/loom.config.luau");
    let broken: [&[u8]; 3] = [b"return {", b"\xff", b""];
    for content in broken {
        fs::write(&manifest, content).unwrap();
        refuses(
            &run("tasks-host", project, "hive", &script),
            "loom.config.luau: ",
        );
    }
    fs::remove_file(&manifest).unwrap();
    fs::create_dir(&manifest).unwrap();
    refuses(
        &run("tasks-host", project, "hive", &script),
        "loom.config.luau: ",
    );
    fs::remove_dir(&manifest).unwrap();
    refuses(
        &run("tasks-host", project, "hive", &script),
        "loom.config.luau: ",
    );
}

/// As before there was `needs`: each host installs it, and finds out what is missing once it has opened the library.
#[test]
fn a_package_that_does_not_say_what_it_needs_installs_with_each_host() {
    build_programs();
    let github = GitHub::start();
    release_hive(&github, "");
    for (host, runs) in [("tasks-host", true), ("minimal-host", false)] {
        let project = project();
        fs::write(project.path().join("main.luau"), HIVE_SCRIPT).unwrap();
        let run = |arguments: &[&str]| {
            let mut command = program(host, project.path(), arguments);
            command.env("NEOC_GITHUB_URL", &github.url);
            command.env("NEOC_ALLOW", "hive").output().unwrap()
        };
        let output = run(&["install", HIVE]);
        assert!(output.status.success(), "{output:?}");
        let output = run(&["main.luau"]);
        if runs {
            assert_hive_ran(&output);
        } else {
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{output:?}");
            assert!(
                error.contains("' is not offered by this program"),
                "{error}"
            );
        }
    }
}

/// Builds the example, and releases it with this in the table `native` of its manifest.
fn release_hive(github: &GitHub, needs: &str) {
    let files = [("init.luau", HIVE_LUAU), ("native.luau", HIVE_TYPES)];
    release_library(github, HIVE, &files, example_library("hive"), needs);
}

fn assert_hive_ran(output: &Output) {
    assert!(output.status.success(), "{output:?}");
    let stdout = str::from_utf8(&output.stdout).unwrap();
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
        let release = stage_of_this_build(Path::new(ORCHARD), local.path(), &results.source);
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

/// Of the records of a staged release, which all have the same.
fn source_of(release: &Path) -> String {
    let files = fs::read_dir(release).unwrap();
    let mut files = files.map(|file| file.unwrap().path());
    let record = files.find(|file| file.extension().is_some_and(|of| of == "json"));
    let record = fs::read(record.expect("the release has no record")).unwrap();
    serde_json::from_slice::<Record>(&record).unwrap().source
}

fn build_programs() {
    packages::build_programs(&["neoc-cli", "neoc-install", "luau-analyze", "minimal-host"]);
}

fn serve(release: &Path) -> GitHub {
    let github = GitHub::start();
    serve_release(&github, REPOSITORY, release);
    github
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

    let locked = locked_copy(project);
    let output = neoc(github, locked.path(), &["install", "--locked"]);
    assert!(output.status.success(), "{output:?}");
    assert!(fs::read(locked.path().join(&installed)).unwrap() == library);

    let path = asset_path(REPOSITORY, &asset(THIS));
    github.serve(&path, [library, b"changed"].concat());
    let tampered = locked_copy(project);
    let before = files_in(tampered.path());
    let output = neoc(github, tampered.path(), &["install"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{output:?}");
    assert!(stderr.contains("is not what it should be"), "{stderr}");
    assert_eq!(files_in(tampered.path()), before);
    github.serve(&path, library.to_vec());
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
        "1 false".to_owned(),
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
