//! One neutral host executable, with nothing of Lute's or Rust's standard library in it, works with any set of installed packages.
//!
//! The host is `tasks-host`. The packages come from a GitHub of the test's own, and its installer installs them:
//!
//! - `orchard`, which `module-bindgen` has made. It stands for a standard library.
//! - `hive`, a hand-written facade over `async fn`s that needs `spawn` and `defer`. It stands for a runtime. It has an alias of its
//!   own that is called like `orchard`.
//! - `pears`, an older package of somebody else: a library with only the first interface, and no `needs`.
//! - `nursery`, which needs more than the host offers.
//! - `bell`, which acts on the program that runs it.
//! - `ledger` and `journal`, two packages with a queue each, which share output, input and the end of the program with `program-host`.
//! - `satchel`, which gets the arguments of the script from `full-host`.
//! - `clock` and `timer`, two native packages whose `Duration`s are not the same type.
//! - `sundial`, a facade in Luau alone over `clock` and `timer`, with a `Duration` of its own.
//! - `sluice`, which keeps a pipe open for the VM that asked for it.
//!
//! `NATIVE_RELEASE` is the folder of a staged release of `orchard`, as for `generated_package`.

mod packages;

use std::{
    collections::{BTreeMap, BTreeSet},
    env::{self, consts::DLL_SUFFIX},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::OnceLock,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use native_release::{THIS, asset};
use tempfile::TempDir;

use packages::{
    HIVE_LUAU, HIVE_NEEDS, HIVE_TYPES, ORCHARD, TAG, asset_path, example_library, files_in,
    github::GitHub, locked_copy, program, program_path, project, release_library, serve_release,
    stage_of_this_build,
};

const HOST: &str = "tasks-host";
/// Every module that a test installs or asks for, so that a denial cannot pass for an absence.
const ALL_ALLOWED: &str =
    "orchard,hive,pears,nursery,bell,ledger,journal,satchel,clock,timer,sundial,sluice";
/// Longer than any program here takes, so that nothing can hang.
const MOST_TIME: Duration = Duration::from_secs(120);

struct Package {
    name: &'static str,
    /// Releases it, and returns its library.
    release: fn(&GitHub) -> Vec<u8>,
    /// Luau that uses it as a script does, and fails if something is wrong.
    uses: &'static str,
    /// A line with a mistake that only the types of the package show.
    wrong: &'static str,
}

const ORCHARD_PACKAGE: Package = Package {
    name: "orchard",
    release: release_orchard,
    uses: r#"
local orchard = require("orchard")
assert(orchard == require("@orchard"))
local greeting: string = orchard.greeting("Ann")
assert(greeting == "Hello, Ann!", greeting)
local name: string, loud: string, is_empty: boolean, words: {string} = orchard.sorted_fruit("ripe pear")
assert(name == "ripe pear" and loud == "RIPE PEAR" and not is_empty and #words == 2)
local stone = orchard.Stone.new()
orchard.weed(stone)
orchard.weed({ "pear" })
orchard.preserve(orchard.Stone.new())
assert(orchard.Stone.dropped() == 1 and not pcall(orchard.weed, stone))
local basket = orchard.packed("pear")
basket:put("plum")
assert(basket:count() == 2 and basket:top() == "plum")
local fruits = {}
for fruit in basket do
    table.insert(fruits, fruit)
end
assert(table.concat(fruits, " ") == "pear plum", table.concat(fruits, " "))
"#,
    wrong: r#"local wrong_orchard: number = require("orchard").greeting("Ann")"#,
};

const HIVE_PACKAGE: Package = Package {
    name: "hive",
    release: release_hive,
    uses: r#"
local hive = require("hive")
assert(hive == require("@hive"))
local opened = hive.open("clover")
assert(opened:gather(2) == "clover load 1 in hive 1")
opened:close()
assert(not pcall(function() return opened:gather(1) end))
local marker: string = hive.marker
assert(marker == "the hive's own marker", marker)
"#,
    wrong: r#"local wrong_hive: number = require("hive").marker"#,
};

const PEARS_PACKAGE: Package = Package {
    name: "pears",
    release: release_pears,
    uses: r#"
local pears = require("pears")
assert(pears == require("@pears"))
local word: string = pears.first_word("ripe pear")
assert(word == "ripe" and pears.count() == 3)
"#,
    wrong: r#"local wrong_pears: number = require("pears").first_word("ripe pear")"#,
};

/// Those that each set of packages is made of.
const PACKAGES: [&Package; 3] = [&ORCHARD_PACKAGE, &HIVE_PACKAGE, &PEARS_PACKAGE];

/// In the order in which they get installed.
const CASES: [&[&str]; 7] = [
    &[],
    &["orchard"],
    &["hive"],
    &["orchard", "hive"],
    &["hive", "orchard"],
    &["pears"],
    &["orchard", "hive", "pears"],
];

fn package(name: &str) -> &'static Package {
    let mut known = PACKAGES.into_iter();
    known.find(|package| package.name == name).unwrap()
}

fn repository(name: &str) -> String {
    format!("example/{name}")
}

/// What is staged in `NATIVE_RELEASE`, or else what cargo builds here.
fn release_orchard(github: &GitHub) -> Vec<u8> {
    let local = TempDir::new().unwrap();
    let staged = env::var_os("NATIVE_RELEASE").map(PathBuf::from);
    let release =
        staged.unwrap_or_else(|| stage_of_this_build(Path::new(ORCHARD), local.path(), "local"));
    serve_release(github, &repository("orchard"), &release);
    fs::read(release.join(asset(THIS))).unwrap()
}

/// With an alias of its own that has the name of another package, which only its files see.
fn release_hive(github: &GitHub) -> Vec<u8> {
    let facade = HIVE_LUAU.replace(
        "return table.freeze({",
        r#"return table.freeze({ marker = require("@self/secret"),"#,
    );
    assert_ne!(facade, HIVE_LUAU);
    let files = [
        ("init.luau", facade.as_str()),
        ("native.luau", HIVE_TYPES),
        // Luau does not look at a `.luaurc` next to an `init.luau`, so another file uses the alias.
        ("secret.luau", r#"return require("@orchard/marker")"#),
        (".luaurc", r#"{ "aliases": { "orchard": "./private" } }"#),
        ("private/marker.luau", r#"return "the hive's own marker""#),
    ];
    let library = example_library("hive");
    release_library(
        github,
        &repository("hive"),
        &files,
        library.clone(),
        HIVE_NEEDS,
    );
    library
}

fn release_pears(github: &GitHub) -> Vec<u8> {
    let types =
        "return (nil :: any) :: { count: () -> number, first_word: (text: string) -> string }";
    let files = [
        ("init.luau", r#"return require("@self/native")"#),
        ("native.luau", types),
    ];
    let library = example_library("old_pears");
    release_library(github, &repository("pears"), &files, library.clone(), "");
    library
}

fn release_nursery(github: &GitHub) -> Vec<u8> {
    let files = [
        (
            "init.luau",
            include_str!("../../neoc-module/examples/nursery.luau"),
        ),
        (
            "native.luau",
            include_str!("../../neoc-module/examples/nursery-native.luau"),
        ),
    ];
    let needs = r#"needs = { "can_ask", "compile", "create_span", "create_vm", "defer", "defer_self", "delay", "load", "objects", "parse", "parse_expr", "resolve_module", "resume", "spawn", "type_of_module", "wait" }"#;
    let library = example_library("nursery");
    release_library(
        github,
        &repository("nursery"),
        &files,
        library.clone(),
        needs,
    );
    library
}

fn release_bell(github: &GitHub) -> Vec<u8> {
    let files = [
        (
            "init.luau",
            include_str!("../../neoc-module/examples/bell.luau"),
        ),
        (
            "native.luau",
            include_str!("../../neoc-module/examples/bell-native.luau"),
        ),
    ];
    let library = example_library("bell");
    release_library(github, &repository("bell"), &files, library.clone(), "");
    library
}

/// The same library under two names, so two libraries of one program.
fn release_ledger_and_journal(github: &GitHub) {
    let files = [
        (
            "init.luau",
            include_str!("../../neoc-module/examples/ledger.luau"),
        ),
        (
            "native.luau",
            include_str!("../../neoc-module/examples/ledger-native.luau"),
        ),
    ];
    let needs = r#"needs = { "exit", "flush_output", "read_input", "share_input" }"#;
    let library = example_library("ledger");
    for name in ["ledger", "journal"] {
        release_library(github, &repository(name), &files, library.clone(), needs);
    }
}

fn release_satchel(github: &GitHub) {
    let types = "return (nil :: any) :: { script_arguments: () -> { string } }";
    let files = [
        ("init.luau", r#"return require("@self/native")"#),
        ("native.luau", types),
    ];
    let needs = r#"needs = { "script_arguments" }"#;
    let library = example_library("satchel");
    release_library(github, &repository("satchel"), &files, library, needs);
}

fn release_sluice(github: &GitHub) {
    let files = [
        (
            "init.luau",
            include_str!("../../neoc-module/examples/sluice.luau"),
        ),
        (
            "native.luau",
            include_str!("../../neoc-module/examples/sluice-native.luau"),
        ),
    ];
    let library = example_library("sluice");
    let needs = r#"needs = { "flush_output", "objects" }"#;
    release_library(github, &repository("sluice"), &files, library, needs);
}

/// Once, before anything runs one of them, so that none changes meanwhile.
fn build_programs() {
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        packages::build_programs(&["neoc-install", "luau-analyze", "minimal-host"]);
    });
}

fn read_on_thread(mut pipe: impl Read + Send + 'static) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut content = Vec::new();
        pipe.read_to_end(&mut content).unwrap();
        content
    })
}

/// What the program prints, into pipes. It is killed if it does not end in time.
fn output_in_time(command: &mut Command) -> Output {
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let stdout = read_on_thread(child.stdout.take().unwrap());
    let stderr = read_on_thread(child.stderr.take().unwrap());
    let deadline = Instant::now() + MOST_TIME;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("{command:?} did not end in time");
        }
        thread::sleep(Duration::from_millis(10));
    };
    Output {
        status,
        stdout: stdout.join().unwrap(),
        stderr: stderr.join().unwrap(),
    }
}

/// A GitHub with releases, and the libraries of those.
struct Published {
    github: GitHub,
    libraries: BTreeMap<&'static str, Vec<u8>>,
}

impl Published {
    fn new() -> Self {
        build_programs();
        let github = GitHub::start();
        let libraries = PACKAGES.map(|package| (package.name, (package.release)(&github)));
        Self {
            github,
            libraries: libraries.into(),
        }
    }

    fn run(&self, host: &str, project: &Path, allowed: &str, arguments: &[&str]) -> Output {
        let mut command = program(host, project, arguments);
        command.env("NEOC_GITHUB_URL", &self.github.url);
        command.env("NEOC_ALLOW", allowed);
        output_in_time(&mut command)
    }

    fn install(&self, host: &str, project: &Path, name: &str) {
        let output = self.run(host, project, "", &["install", &repository(name)]);
        assert!(output.status.success(), "{output:?}");
    }

    /// A project with these packages, which `tasks-host` has installed.
    fn project_with(&self, names: &[&str]) -> TempDir {
        let project = project();
        for name in names {
            self.install(HOST, project.path(), name);
        }
        project
    }

    /// Runs the script with everything allowed, and returns what it prints.
    fn script_output(&self, host: &str, project: &Path, script: &str) -> String {
        self.output_allowed(host, project, script, ALL_ALLOWED)
    }

    fn output_allowed(&self, host: &str, project: &Path, script: &str, allowed: &str) -> String {
        fs::write(project.join("main.luau"), script).unwrap();
        let output = self.run(host, project, allowed, &["main.luau"]);
        assert!(output.status.success(), "{script}\n{output:?}");
        text_of(&output.stdout)
    }

    fn assert_refused(&self, host: &str, project: &Path, script: &str, allowed: &str, why: &str) {
        fs::write(project.join("main.luau"), script).unwrap();
        let output = self.run(host, project, allowed, &["main.luau"]);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{script}\n{output:?}");
        assert!(error.contains(why), "{error}");
    }
}

/// With the line ends of all systems alike.
fn text_of(printed: &[u8]) -> String {
    String::from_utf8(printed.to_vec())
        .unwrap()
        .replace("\r\n", "\n")
}

/// A script that uses these packages, and finds no other one.
fn script_for(present: &[&str]) -> String {
    let mut script = "--!strict\n".to_owned();
    for name in present {
        let uses = package(name).uses;
        script += &format!("do\n{uses}\nprint(\"{name}\")\nend\n");
    }
    for package in PACKAGES {
        let name = package.name;
        if !present.contains(&name) {
            script += &format!(
                "assert(not pcall(require, \"{name}\") and not pcall(require, \"@{name}\"))\n"
            );
        }
    }
    // The alias of the hive's own is for its files only.
    script += "assert(not pcall(require, \"@orchard/marker\") and not pcall(require, \"orchard/marker\"))\n";
    script + "print(\"done\")\n"
}

fn printed_for(present: &[&str]) -> String {
    let lines = present.iter().chain([&"done"]);
    lines.map(|line| format!("{line}\n")).collect()
}

/// The packages in the folder of the project, as `NAME@TAG`.
fn installed_in(project: &Path) -> BTreeSet<String> {
    let folder = project.join("neoc_packages/github.com/example");
    let Ok(entries) = fs::read_dir(folder) else {
        return BTreeSet::new();
    };
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.collect()
}

fn assert_installed(project: &Path, names: &[&str]) {
    let expected = names.iter().map(|name| format!("{name}@{TAG}"));
    assert_eq!(installed_in(project), expected.collect(), "{names:?}");
}

/// All files and folders from the project on, with their contents.
fn relative_files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let files = files_in(folder).into_iter();
    let relative =
        |(path, content): (PathBuf, _)| (path.strip_prefix(folder).unwrap().to_owned(), content);
    files.map(relative).collect()
}

/// Each package that is there is refused until it is allowed.
fn assert_each_needs_permission(published: &Published, project: &Path, names: &[&str]) {
    for name in names {
        let script = format!("require(\"{name}\")");
        let denied = format!("permission denied for {name}");
        published.assert_refused(HOST, project, &script, "", &denied);
    }
}

fn analyze(project: &Path, file: &str, script: &str) -> Output {
    fs::write(project.join(file), script).unwrap();
    let mut command = program("luau-analyze", project, &["--bare-packages", file]);
    let output = output_in_time(&mut command);
    fs::remove_file(project.join(file)).unwrap();
    output
}

/// The checker knows what the script knows: it takes the script, and refuses a wrong type and the private alias.
fn assert_checker_agrees(project: &Path, names: &[&str]) {
    let output = analyze(project, "right.luau", &script_for(names));
    assert!(output.status.success(), "{names:?}: {output:?}");

    let mut wrong = vec!["--!strict"];
    wrong.extend(names.iter().map(|name| package(name).wrong));
    wrong.push(r#"local private = require("@orchard/marker")"#);
    let output = analyze(project, "wrong.luau", &wrong.join("\n"));
    assert_eq!(output.status.code(), Some(1), "{names:?}: {output:?}");
    let printed = [output.stdout, output.stderr].concat();
    let printed = String::from_utf8_lossy(&printed);
    let lines = printed.lines().filter(|line| line.contains("Error"));
    let lines = lines.filter_map(|line| line.split_once("wrong.luau(")?.1.split(',').next());
    let lines: BTreeSet<usize> = lines.map(|line| line.parse().unwrap()).collect();
    assert_eq!(lines, (2..=wrong.len()).collect(), "{names:?}: {printed}");
}

/// Somebody else gets the same from the lock file, and the script does the same there.
fn assert_locked_install_is_the_same(published: &Published, project: &Path, printed: &str) {
    let copy = locked_copy(project);
    fs::copy(project.join("main.luau"), copy.path().join("main.luau")).unwrap();
    let output = published.run(HOST, copy.path(), "", &["install", "--locked"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(relative_files(copy.path()), relative_files(project));
    let output = published.run(HOST, copy.path(), ALL_ALLOWED, &["main.luau"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(text_of(&output.stdout), printed);
}

/// Nothing comes of an installation if the library of any package has changed on the server.
fn assert_changed_libraries_are_refused(published: &Published, project: &Path, names: &[&str]) {
    for name in names {
        let library = &published.libraries[name];
        let path = asset_path(&repository(name), &asset(THIS));
        published
            .github
            .serve(&path, [library, &b"changed"[..]].concat());
        let copy = locked_copy(project);
        let before = files_in(copy.path());
        let output = published.run(HOST, copy.path(), "", &["install", "--locked"]);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name}: {output:?}");
        assert!(error.contains("is not what it should be"), "{error}");
        assert_eq!(files_in(copy.path()), before, "{name}");
        published.github.serve(&path, library.clone());
    }
}

fn assert_case_works(published: &Published, names: &[&str]) {
    let project = published.project_with(names);
    let project = project.path();
    assert_installed(project, names);
    assert_each_needs_permission(published, project, names);
    let printed = published.script_output(HOST, project, &script_for(names));
    assert_eq!(printed, printed_for(names), "{names:?}");
    assert_checker_agrees(project, names);
    // Without packages there is no lock file.
    if !names.is_empty() {
        assert_locked_install_is_the_same(published, project, &printed);
        assert_changed_libraries_are_refused(published, project, names);
    }
}

#[test]
fn one_host_executable_works_with_each_set_of_packages() {
    let published = Published::new();
    let host = fs::read(program_path(HOST)).unwrap();
    for names in CASES {
        println!("packages: {names:?}");
        assert_case_works(&published, names);
    }
    assert!(fs::read(program_path(HOST)).unwrap() == host);
}

/// Else `old_pears` would not stand for a library of an older kind.
#[test]
fn the_older_library_has_only_the_first_interface() {
    let has = |library: &[u8], name: &str| {
        let name = name.as_bytes();
        library.windows(name.len()).any(|window| window == name)
    };
    let older = example_library("old_pears");
    assert!(has(&older, "neoc_module_v1"));
    assert!(!has(&older, "neoc_module_v2"));
    // Else the search would find nothing in any library.
    assert!(has(&example_library("hive"), "neoc_module_v2"));
}

/// Installs both, and then takes `removed` out of the manifest.
fn assert_removal(published: &Published, kept: &str, removed: &str) {
    let project = published.project_with(&[kept]);
    let project = project.path();
    let manifest = project.join("loom.config.luau");
    let without = fs::read(&manifest).unwrap();
    published.install(HOST, project, removed);
    assert_installed(project, &[kept, removed]);

    fs::write(&manifest, without).unwrap();
    let output = published.run(HOST, project, "", &["install"]);
    assert!(output.status.success(), "{output:?}");
    assert_installed(project, &[kept]);
    for file in ["neoc.lock", ".luaurc"] {
        let content = fs::read_to_string(project.join(file)).unwrap();
        assert!(!content.contains(&repository(removed)), "{content}");
        assert!(content.contains(kept), "{content}");
    }
    let printed = published.script_output(HOST, project, &script_for(&[kept]));
    assert_eq!(printed, printed_for(&[kept]));
}

#[test]
fn a_removed_package_is_gone_and_the_other_one_works() {
    let published = Published::new();
    assert_removal(&published, "orchard", "hive");
    assert_removal(&published, "hive", "orchard");
}

/// What the module in `child.luau` of the project has for another VM.
const CHILD: &str = r#"
local count = 0
return {
    bump = function()
        count += 1
        return count
    end,
    first_word = function()
        return require("pears").first_word("ripe pear")
    end,
    other_pears = function()
        return tostring(select(2, pcall(require, "./other/pears/native")))
    end,
}
"#;

const NURSERY_SCRIPT: &str = r#"
local nursery = require("nursery")
assert(nursery.grow("pear", 1) == "pear tree")
assert(require("pears").count() == 3)
local vm = nursery.create_vm("./child")
assert(vm.bump() == 1 and vm.bump() == 2)
assert(require("./child").bump() == 1)
assert(nursery.create_vm("./child").bump() == 1)
-- The other VM has the same packages and permissions, and each name means the same module in all of them.
assert(vm.first_word() == "ripe")
local problem = vm.other_pears()
assert(string.find(problem, "there is another native module `pears` already", 1, true), problem)
print("grown")
"#;

/// A module that is not from the package with this name, but has it.
fn write_other(project: &Path, name: &str, library: &[u8]) {
    let folder = project.join("other").join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("native.luau"), "").unwrap();
    fs::write(folder.join(format!("native{DLL_SUFFIX}")), library).unwrap();
}

#[test]
fn a_package_that_needs_more_than_the_host_offers_is_refused_before_its_download() {
    const REFUSAL: &str = "it needs what is not offered by this program: `compile`, `create_span`, `create_vm`, `defer_self`, `load`, `parse`, `parse_expr`, `resolve_module`, `resume`, `type_of_module`";
    let published = Published::new();
    release_nursery(&published.github);
    let names = ["orchard", "hive", "pears"];
    let project = published.project_with(&names);
    let project = project.path();
    fs::write(project.join("main.luau"), script_for(&names)).unwrap();
    let before = files_in(project);

    published.github.forget_requests();
    let output = published.run(HOST, project, "", &["install", "example/nursery"]);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{output:?}");
    assert!(error.contains(REFUSAL), "{error}");
    let library = asset_path(&repository("nursery"), &asset(THIS));
    assert!(!published.github.was_asked_for(&library));
    assert_eq!(files_in(project), before);
    let script = script_for(&names);
    assert_eq!(
        published.script_output(HOST, project, &script),
        printed_for(&names)
    );

    published.install("full-host", project, "nursery");
    // The search would else prove nothing.
    assert!(published.github.was_asked_for(&library));
    fs::write(project.join("child.luau"), CHILD).unwrap();
    write_other(project, "pears", &published.libraries["pears"]);
    let printed = published.script_output("full-host", project, NURSERY_SCRIPT);
    assert_eq!(printed, "grown\n");

    let script = "require('nursery')";
    published.assert_refused(HOST, project, script, ALL_ALLOWED, REFUSAL);
    fs::write(project.join("main.luau"), script_for(&names)).unwrap();
    let output = published.run(HOST, project, ALL_ALLOWED, &["main.luau"]);
    assert!(output.status.success(), "{output:?}");
}

/// The same bound as in `orchard-native`'s `collecting`: each basket holds 1 MB, and Luau sees little of it.
const FORGOTTEN_BASKETS: &str = r#"
local orchard = require("orchard")
local alive = setmetatable({}, { __mode = "k" })
local fruit, most = string.rep("x", 2 ^ 20), 0
for _ = 1, 300 do
    local basket = orchard.packed("pear")
    basket:put(fruit)
    alive[basket] = true
    local count = 0
    for _ in alive do
        count += 1
    end
    most = math.max(most, count)
end
assert(most < 140, `{most} of 300 baskets alive at once`)
print("collected")
"#;

/// The hive notices soon that nobody waits any more, and goes on.
const CLOSED_WAIT: &str = r#"
local hive = require("hive")
local native = require("./neoc_packages/github.com/example/hive@v1.0.0/hive/native")
local opened = hive.open("clover")
local waiting = coroutine.create(function()
    opened:gather(100000000)
end)
assert(coroutine.resume(waiting))
assert(coroutine.status(waiting) == "suspended" and native.unfinished() == 0)
coroutine.close(waiting)
local loads = 0
repeat
    loads += 1
    assert(opened:gather(10) == `clover load {loads} in hive 1`)
until native.unfinished() > 0 or loads == 100
assert(native.unfinished() == 1 and native.closed() == 0, native.unfinished())
print("dropped")
"#;

/// Ends with the hive open, while the call that nobody waits for still runs.
const OPEN_AT_THE_END: &str = r#"
local opened = require("hive").open("clover")
local waiting = coroutine.create(function()
    opened:gather(100000000)
end)
assert(coroutine.resume(waiting))
coroutine.close(waiting)
print("end")
"#;

#[test]
fn collection_cancellation_and_shutdown_work_through_installed_packages() {
    let published = Published::new();
    let project = published.project_with(&["orchard", "hive"]);
    let project = project.path();
    for (script, printed) in [
        (FORGOTTEN_BASKETS, "collected\n"),
        (CLOSED_WAIT, "dropped\n"),
        (OPEN_AT_THE_END, "end\n"),
    ] {
        assert_eq!(published.script_output(HOST, project, script), printed);
    }
}

const PRINT_AND_LEAVE: &str = r#"--!strict
local bell = require("bell").open(...)
print("first")
bell.ring("second\n")
print("third")
print(#bell.arguments)
for _, argument in bell.arguments do
    print(`<{argument}>`)
end
print("last")
bell.leave(3)
print("never")
"#;

#[test]
fn a_package_writes_behind_print_ends_the_program_and_takes_the_arguments() {
    let published = Published::new();
    release_bell(&published.github);
    let project = published.project_with(&["bell"]);
    let project = project.path();
    fs::write(project.join("main.luau"), PRINT_AND_LEAVE).unwrap();
    let arguments = ["main.luau", "", "--allow", "two words", "pêche"];
    let output = published.run(HOST, project, "bell", &arguments);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    // As with `neoc`, the script itself is the first.
    let expected =
        "first\nsecond\nthird\n5\n<main.luau>\n<>\n<--allow>\n<two words>\n<pêche>\nlast\n";
    assert_eq!(text_of(&output.stdout), expected);
}

const SHARE_THE_PROGRAM: &str = r#"
local ledger = require("ledger")
local journal = require("journal")
print("first")
ledger.say("second")
print("third")
ledger.share_input()
assert(ledger.read_input() == nil, "there is no input")
journal.hold(60000)
journal.queue("fourth")
ledger.exit(7)
print("never")
"#;

#[test]
fn installed_packages_share_the_program_only_with_a_host_that_offers_it() {
    const REFUSAL: &str = "it needs what is not offered by this program: `exit`, `flush_output`, `read_input`, `share_input`";
    let published = Published::new();
    release_ledger_and_journal(&published.github);
    let project = project();
    let project = project.path();

    published.github.forget_requests();
    let output = published.run(HOST, project, "", &["install", &repository("ledger")]);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{output:?}");
    assert!(error.contains(REFUSAL), "{error}");
    let library = asset_path(&repository("ledger"), &asset(THIS));
    assert!(!published.github.was_asked_for(&library));

    for name in ["ledger", "journal"] {
        published.install("program-host", project, name);
    }
    assert!(published.github.was_asked_for(&library));
    fs::write(project.join("main.luau"), SHARE_THE_PROGRAM).unwrap();
    let output = published.run("program-host", project, "ledger,journal", &["main.luau"]);
    assert_eq!(output.status.code(), Some(7), "{output:?}");
    // The other library has written what it held back.
    assert_eq!(text_of(&output.stdout), "first\nsecond\nthird\nfourth\n");
    published.assert_refused(HOST, project, "require('ledger')", ALL_ALLOWED, REFUSAL);
}

/// One package gets the arguments, a second one ends the program with them, and a third one still has a line to write.
const ALL_OF_THE_PROGRAM: &str = r#"
local arguments = require("satchel").script_arguments()
local ledger = require("ledger")
local journal = require("journal")
print(#arguments)
for _, argument in arguments do
    ledger.say(`<{argument}>`)
end
print("last")
assert(ledger.read_input() == nil, "there is no input")
journal.hold(60000)
journal.queue("queued")
ledger.exit(tonumber(arguments[2]))
print("never")
"#;

#[test]
fn installed_packages_get_the_arguments_and_share_the_program_at_once() {
    const REFUSAL: &str = "it needs what is not offered by this program: `script_arguments`";
    let published = Published::new();
    release_ledger_and_journal(&published.github);
    release_satchel(&published.github);
    let project = published.project_with(&["orchard", "hive"]);
    let project = project.path();
    for name in ["ledger", "journal", "satchel"] {
        published.install("full-host", project, name);
    }
    fs::write(project.join("main.luau"), ALL_OF_THE_PROGRAM).unwrap();
    let arguments = ["main.luau", "7", "", "--allow", "pêche"];
    let output = published.run("full-host", project, "satchel,ledger,journal", &arguments);
    assert_eq!(output.status.code(), Some(7), "{output:?}");
    let expected = "5\n<main.luau>\n<7>\n<>\n<--allow>\n<pêche>\nlast\nqueued\n";
    assert_eq!(text_of(&output.stdout), expected);

    // The other packages of the project still work with a host that offers less.
    let names = ["orchard", "hive"];
    let printed = published.script_output(HOST, project, &script_for(&names));
    assert_eq!(printed, printed_for(&names));
    published.assert_refused(HOST, project, "require('satchel')", ALL_ALLOWED, REFUSAL);
}

const CLOCK_TYPES: &str = "
export type Duration = {
    as_secs_f64: (self: Duration) -> number,
    checked_sub: (self: Duration, other: Duration) -> Duration?,
}
return (nil :: any) :: {
    Duration: { from_secs_f64: (seconds: number) -> Duration },
    freed: () -> number,
}
";

const TIMER_TYPES: &str = "
export type Duration = { as_secs_f64: (self: Duration) -> number }
return (nil :: any) :: {
    Duration: { from_secs_f64: (seconds: number) -> Duration },
    wait_ms: (duration: Duration) -> number,
    double: (duration: Duration) -> (),
    stop: (duration: Duration) -> (),
    freed: () -> number,
}
";

/// Releases `sundial` and the two packages that it depends on, and returns the library of `timer`.
fn release_sundial(github: &GitHub) -> Vec<u8> {
    let release_native = |name: &str, types: &str, needs: &str| {
        let files = [
            ("init.luau", r#"return require("@self/native")"#),
            ("native.luau", types),
        ];
        let library = example_library(name);
        release_library(github, &repository(name), &files, library.clone(), needs);
        library
    };
    let needs = r#"needs = { "objects", "optional_objects" }"#;
    release_native("clock", CLOCK_TYPES, needs);
    let timer = release_native("timer", TIMER_TYPES, r#"needs = { "objects" }"#);

    let dependencies = ["clock", "timer"].map(|name| {
        let source = format!("https://github.com/{}", repository(name));
        format!(r#"{name} = {{ rev = "{TAG}", source = "{source}", sourceKind = "github" }}"#)
    });
    let manifest = format!(
        "return {{ package = {{ name = \"sundial\", dependencies = {{ {} }} }} }}",
        dependencies.join(", ")
    );
    let files = [
        ("init.luau", include_str!("packages/sundial.luau")),
        ("loom.config.luau", &manifest),
    ];
    let files = files.map(|(name, text)| (name.to_owned(), text.to_owned()));
    github.release(&repository("sundial"), TAG, &files);
    timer
}

/// What the scripts with `sundial` start with. `refused` fails unless the call fails with this text.
const REFUSED: &str = r#"
local function refused(why: string, call: (...any) -> ...any, ...: any)
    local ok, problem = pcall(call, ...)
    assert(not ok, `not refused: {why}`)
    assert(string.find(tostring(problem), why, 1, true), problem)
end
"#;

/// Loads the facade and makes values of its own, which asks for no permission.
const NOTHING_ALLOWED: &str = r#"
local sundial = require("sundial")
local two, half = sundial.seconds(2), sundial.seconds(0.5)
for _ = 1, 2 do
    refused("permission denied for clock", sundial.difference, two, half)
    refused("permission denied for timer", sundial.wait_ms, two)
end
assert(table.isfrozen(two) and next(two :: any) == nil)
assert(tostring(two) == "sundial.Duration" and table.isfrozen(getmetatable(two :: any)))
refused("this is not a Duration of sundial", sundial.wait_ms, {})
refused("this is not a Duration of sundial", sundial.difference, two, setmetatable({}, {}))
print("done")
"#;

const ONLY_CLOCK: &str = r#"
local sundial = require("sundial")
local two, half = sundial.seconds(2), sundial.seconds(0.5)
assert(sundial.difference(two, half))
assert(sundial.difference(half, two) == nil)
refused("permission denied for timer", sundial.wait_ms, two)
refused("permission denied for timer", sundial.wait_ms, two)
print("done")
"#;

const ONLY_TIMER: &str = r#"
local sundial = require("sundial")
local two, half = sundial.seconds(2), sundial.seconds(0.5)
assert(sundial.wait_ms(two) == 2000)
refused("permission denied for clock", sundial.difference, two, half)
refused("permission denied for clock", sundial.difference, two, half)
print("done")
"#;

const BOTH: &str = r#"
local sundial = require("sundial")
local difference = sundial.difference(sundial.seconds(2), sundial.seconds(0.5))
assert(difference)
local milliseconds = sundial.wait_ms(difference)
assert(milliseconds == 1500, `{milliseconds}`)
print("done")
"#;

/// With only `clock` allowed. The first two lines show that the paths lead to the libraries.
const RAW_IMPORTS: &str = r#"
assert(require("./neoc_packages/github.com/example/clock@v1.0.0/clock/native").freed() == 0)
refused("permission denied for timer", require, "./neoc_packages/github.com/example/timer@v1.0.0/timer/native")
refused("@clock is not a valid alias", require, "clock")
refused("@timer is not a valid alias", require, "timer")
print("done")
"#;

/// With only `clock` allowed, in a project that calls the folder of `timer` `clock`.
const ALIAS_CALLED_CLOCK: &str = r#"
refused("permission denied for timer", require, "@clock/native")
refused("permission denied for timer", require, "@clock")
refused("permission denied for timer", require, "clock")
print("done")
"#;

/// With only `clock` allowed.
const OTHER_CLOCK: &str = r#"
local sundial = require("sundial")
assert(sundial.difference(sundial.seconds(2), sundial.seconds(0.5)))
refused("there is another native module `clock` already", require, "./other/clock/native")
print("done")
"#;

const RAW_DURATIONS: &str = r#"
local clock = require("./neoc_packages/github.com/example/clock@v1.0.0/clock/native")
local timer = require("./neoc_packages/github.com/example/timer@v1.0.0/timer/native")
local theirs = clock.Duration.from_secs_f64(1.5)
local why = "this Duration is of another module, which has a type of its own"
refused(why, timer.wait_ms, theirs)
refused(why, timer.stop, theirs)
assert(clock.freed() == 0 and theirs:as_secs_f64() == 1.5)
local copy = timer.Duration.from_secs_f64(theirs:as_secs_f64())
timer.double(copy)
assert(copy:as_secs_f64() == 3 and theirs:as_secs_f64() == 1.5)
print("done")
"#;

/// Runs each script with `refused`, and with only these modules allowed.
fn assert_done(published: &Published, project: &Path, allowed: &str, script: &str) {
    let script = format!("{REFUSED}{script}");
    let printed = published.output_allowed(HOST, project, &script, allowed);
    assert_eq!(printed, "done\n", "{allowed}: {script}");
}

#[test]
fn a_facade_over_two_native_packages_keeps_their_permissions_apart() {
    let published = Published::new();
    release_sundial(&published.github);
    let project = published.project_with(&["sundial"]);
    let project = project.path();
    assert_installed(project, &["clock", "sundial", "timer"]);

    for (allowed, script) in [
        ("", NOTHING_ALLOWED),
        ("sundial", NOTHING_ALLOWED),
        ("clock", ONLY_CLOCK),
        ("timer", ONLY_TIMER),
        ("clock,timer", BOTH),
        ("clock,timer", RAW_DURATIONS),
    ] {
        assert_done(&published, project, allowed, script);
    }

    let output = analyze(project, "right.luau", &format!("--!strict\n{BOTH}"));
    assert!(output.status.success(), "{output:?}");
    // The facade itself, against the types of both packages.
    let facade = "neoc_packages/github.com/example/sundial@v1.0.0/sundial/init.luau";
    let mut command = program("luau-analyze", project, &["--bare-packages", facade]);
    let output = output_in_time(&mut command);
    assert!(output.status.success(), "{output:?}");
    let wrong = "--!strict\nlocal wrong: number = require(\"sundial\").seconds(1)";
    let output = analyze(project, "wrong.luau", wrong);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let printed = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
    assert!(
        printed.contains("wrong.luau(2,") && printed.contains("number"),
        "{printed}"
    );
}

#[test]
fn a_package_behind_a_facade_keeps_its_own_permission_by_any_path() {
    let published = Published::new();
    let timer = release_sundial(&published.github);
    let project = published.project_with(&["sundial"]);
    let project = project.path();
    assert_done(&published, project, "clock", RAW_IMPORTS);

    write_other(project, "clock", &timer);
    assert_done(&published, project, "clock", OTHER_CLOCK);

    // Next to the aliases that the installer has written.
    let luaurc = project.join(".luaurc");
    let written = fs::read_to_string(&luaurc).unwrap();
    let alias = r#""clock": "./neoc_packages/github.com/example/timer@v1.0.0/timer","#;
    let aliased = written.replacen(r#""aliases": {"#, &format!(r#""aliases": {{ {alias}"#), 1);
    assert_ne!(aliased, written, "{written}");
    fs::write(&luaurc, aliased).unwrap();
    assert_done(&published, project, "clock", ALIAS_CALLED_CLOCK);
}

/// A project with `sluice`, and with what gives it other VMs and ends the program.
fn project_with_sluice() -> (Published, TempDir) {
    let published = Published::new();
    release_sluice(&published.github);
    release_nursery(&published.github);
    release_ledger_and_journal(&published.github);
    let project = project();
    for name in ["sluice", "nursery", "ledger"] {
        published.install("full-host", project.path(), name);
    }
    fs::write(project.path().join("sluice_child.luau"), SLUICE_CHILD).unwrap();
    (published, project)
}

/// What the module in `sluice_child.luau` of the project has for another VM.
const SLUICE_CHILD: &str = r#"
local nursery = require("nursery")
local sluice = require("sluice")
local ledger = require("ledger")
return {
    -- Nobody waits for what this starts.
    start = function(number: number)
        local own = sluice.open()
        own:write("its own")
        nursery.spawn(function()
            print(`of main: {sluice.drain(number)}`)
            own:write(" gate")
            own:close()
            print(`of the child: {sluice.drain(own:number())}`)
        end)
    end,
    leave = function()
        local gate = sluice.open()
        gate:write("of the child")
        sluice.report(gate:number())
        ledger.exit(3)
    end,
}
"#;

/// Ends with its gate open, which another VM reads. The gate is a global, so that the collector does not get it first.
const END_WITH_AN_OPEN_GATE: &str = r#"
local child = require("nursery").create_vm("./sluice_child")
KEPT = require("sluice").open()
KEPT:write("water")
child.start(KEPT:number())
print("end of main")
"#;

/// The same, but the coroutine that opened the gate is closed while it waits. That closes no gate that the script still has.
const END_AFTER_A_CANCEL: &str = r#"
local child = require("nursery").create_vm("./sluice_child")
local waiting = coroutine.create(function()
    KEPT = require("sluice").open()
    KEPT:write("wa")
    coroutine.yield()
end)
assert(coroutine.resume(waiting))
assert(coroutine.close(waiting))
KEPT:write("ter")
child.start(KEPT:number())
print("end of main")
"#;

const EXIT_WITH_AN_OPEN_GATE: &str = r#"
local sluice = require("sluice")
print("printed")
local gate = sluice.open()
gate:write("water")
sluice.report(gate:number())
require("ledger").exit(7)
print("never")
"#;

const EXIT_IN_ANOTHER_VM: &str = r#"
local sluice = require("sluice")
local child = require("nursery").create_vm("./sluice_child")
local gate = sluice.open()
gate:write("of main")
sluice.report(gate:number())
print("main")
child.leave()
print("never")
"#;

#[test]
fn what_a_package_has_open_is_closed_before_the_host_waits_for_other_vms() {
    let (published, project) = project_with_sluice();
    let project = project.path();
    let expected = "end of main\nof main: water\nof the child: its own gate\n";
    for script in [END_WITH_AN_OPEN_GATE, END_AFTER_A_CANCEL] {
        let printed = published.script_output("full-host", project, script);
        assert_eq!(printed, expected, "{script}");
    }

    let script = format!("{END_WITH_AN_OPEN_GATE}error('on purpose')");
    fs::write(project.join("main.luau"), script).unwrap();
    let output = published.run("full-host", project, ALL_ALLOWED, &["main.luau"]);
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(text_of(&output.stdout), expected, "{output:?}");
}

#[test]
fn exit_from_another_package_closes_what_the_vm_that_calls_it_has_open() {
    let (published, project) = project_with_sluice();
    let project = project.path();
    for (script, status, printed) in [
        (EXIT_WITH_AN_OPEN_GATE, 7, "printed\ndrained: water\n"),
        // The gate of main is in another VM, which still runs.
        (EXIT_IN_ANOTHER_VM, 3, "main\ndrained: of the child\n"),
    ] {
        fs::write(project.join("main.luau"), script).unwrap();
        let output = published.run("full-host", project, ALL_ALLOWED, &["main.luau"]);
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert_eq!(text_of(&output.stdout), printed, "{output:?}");
    }
}
