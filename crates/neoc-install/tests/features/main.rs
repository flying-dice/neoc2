//! Runs the features about packages and editors against the real programs and a GitHub of its own.

mod editor;
mod git;
mod github;

use std::{
    collections::BTreeMap,
    env::consts::{DLL_PREFIX, DLL_SUFFIX, EXE_SUFFIX},
    fs, mem,
    path::{Component, Path, PathBuf},
    process::{Command, Output, Stdio},
};

#[cfg(unix)]
use std::{
    io::{ErrorKind, Read},
    net::{TcpListener, TcpStream},
    process::Child,
    thread,
    time::{Duration, Instant},
};

use cucumber::{World as _, cli, gherkin::Step, given, then, when, writer::Stats as _};
use jsonc_parser::{ParseOptions, cst::CstRootNode};
use neoc_packages::installer;
use tempfile::TempDir;

use editor::Editor;
use git::Repositories;
use github::{GitHub, archive};

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../requirements/features");
/// `target`, where cargo puts its `tmp`.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");
const TYPES_OF_ORCHARD: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../orchard-native/generated/native.luau"
);
const NEEDS_OF_ORCHARD: &str = r#""anything", "can_ask", "items", "listed_results", "loops", "objects", "objects_in_results", "optional_integers", "optional_objects", "several_in_loops", "several_results""#;
const MY_SYSTEM: &str = env!("SYSTEM");
const MANIFEST: &str = "loom.config.luau";
const OTHER_SYSTEM: &str = "z80-sharp-mz700";
/// Shipped together with `neoc`, in the same version.
const MY_NEOC: &str = env!("CARGO_PKG_VERSION");
const OTHER_NEOC: &str = "0.0.0";
const TYPES_OF_STD: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../rust-std/generated/std.luau"
);
const LUTE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/lute");
/// Where `lute setup` writes the types, by the version in `vendor/lute/CMakeBuild/get_version.cmake`.
const TYPES_OF_LUTE: &str = ".lute/typedefs/1.0.0";

/// What an editor shows.
#[derive(Debug)]
enum Told {
    Completions(Vec<String>),
    Text(String),
    /// Each with its line.
    Errors(Vec<(u64, String)>),
}

#[derive(Debug, cucumber::World)]
#[world(init = Self::new)]
struct World {
    project: TempDir,
    /// The home folder that `neoc` and the language server see.
    home: TempDir,
    /// The last that the editor was told.
    told: Option<Told>,
    github: GitHub,
    repositories: Repositories,
    /// Where `neoc` looks for GitHub.
    url: String,
    /// All files of the project before the last run, with their contents.
    before: BTreeMap<PathBuf, Vec<u8>>,
    output: Option<Output>,
    /// To a server that does not answer.
    #[cfg(unix)]
    connection: Option<TcpStream>,
    /// Of programs that ran at the same time, with their arguments.
    at_once: Vec<(String, Output)>,
}

impl World {
    fn new() -> Self {
        let github = GitHub::start();
        let project = TempDir::new().unwrap();
        let path = project.path().canonicalize().unwrap();
        for path in [&path, project.path()] {
            let around = path
                .ancestors()
                .find(|folder| folder.join(MANIFEST).exists());
            assert_eq!(around, None, "neoc would change this project instead");
        }
        Self {
            project,
            home: TempDir::new().unwrap(),
            told: None,
            url: github.url.clone(),
            github,
            repositories: Repositories::new(),
            before: BTreeMap::new(),
            output: None,
            #[cfg(unix)]
            connection: None,
            at_once: Vec::new(),
        }
    }

    /// Of a file in the project. A scenario must not lead out of it: some steps delete.
    fn path(&self, file: &str) -> PathBuf {
        let mut parts = Path::new(file).components();
        let is_inside = parts.all(|part| matches!(part, Component::Normal(_)));
        assert!(is_inside, "`{file}` is not in the project");
        self.project.path().join(file)
    }

    fn run(&mut self, arguments: &str) {
        self.run_in("", arguments);
    }

    fn run_in(&mut self, folder: &str, arguments: &str) {
        let mut command = self.command(arguments);
        command.current_dir(self.project.path().join(folder));
        self.run_command(command);
    }

    /// The installer itself, without `neoc`.
    fn run_installer(&mut self, options: &[&str], arguments: &str) {
        let mut command = self.program("neoc-install");
        command.args(options);
        command.args(self.fill_in(arguments).split_whitespace());
        self.run_command(command);
    }

    fn run_command(&mut self, mut command: Command) {
        self.before = files_in(self.project.path());
        self.github.forget_requests();
        self.output = Some(command.output().unwrap());
    }

    /// Puts in what only this run of the test knows.
    fn fill_in(&self, text: &str) -> String {
        let folder = self.repositories.folder().to_str().unwrap();
        let project = self.project.path().to_str().unwrap();
        text.replace("{server}", &self.github.url)
            .replace("{project}", project)
            .replace("{folder}", folder)
            .replace("{my neoc}", MY_NEOC)
            .replace("<my system>", MY_SYSTEM)
            .replace("<my other C library>", &with_other_c_library())
    }

    fn command(&self, arguments: &str) -> Command {
        let mut command = self.program("neoc");
        command.args(self.fill_in(arguments).split_whitespace());
        command
    }

    fn program(&self, name: &str) -> Command {
        let program = Path::new(TARGET).join(format!("debug/{name}{EXE_SUFFIX}"));
        let mut command = Command::new(program);
        command
            .current_dir(self.project.path())
            .env("HOME", self.home.path())
            .env("NEOC_GITHUB_URL", &self.url);
        Repositories::answer_ssh(&mut command);
        command
    }

    fn editor(&self) -> Editor {
        let project = self.project.path().canonicalize().unwrap();
        Editor::open(&project, self.home.path())
    }

    fn completions(&self) -> &[String] {
        match &self.told {
            Some(Told::Completions(names)) => names,
            other => panic!("the editor was not asked what can follow: {other:?}"),
        }
    }

    fn errors(&self) -> &[(u64, String)] {
        match &self.told {
            Some(Told::Errors(errors)) => errors,
            other => panic!("the editor has not checked a file: {other:?}"),
        }
    }

    fn output(&self) -> &Output {
        self.output.as_ref().expect("nothing was run")
    }

    fn stdout(&self) -> String {
        String::from_utf8(self.output().stdout.clone()).unwrap()
    }

    fn stderr(&self) -> String {
        String::from_utf8(self.output().stderr.clone()).unwrap()
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.path(file)).unwrap()
    }

    /// The folder that an alias leads to, by the `.luaurc` in this folder of the project.
    fn follow(&self, folder: &str, alias: &str) -> PathBuf {
        let folder = self.path(folder);
        let text = fs::read_to_string(folder.join(".luaurc")).unwrap();
        let root = CstRootNode::parse(&text, &ParseOptions::default()).unwrap();
        let aliases = root
            .object_value()
            .unwrap()
            .object_value("aliases")
            .unwrap();
        let path = aliases.get(alias).expect(&text).value().unwrap();
        let path = path.as_string_lit().unwrap().decoded_value().unwrap();
        folder.join(path)
    }
}

fn files_in(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_in(&path));
            // So that a new folder without a file counts too.
            files.insert(path, Vec::new());
        } else {
            let content = fs::read(&path).unwrap();
            files.insert(path, content);
        }
    }
    files
}

fn folder_of(package: &str) -> String {
    format!("neoc_packages/github.com/{package}")
}

fn rows(step: &Step) -> &[Vec<String>] {
    &step.table.as_ref().expect("the step has no table").rows
}

fn text(step: &Step) -> &str {
    let text = step.docstring().expect("the step has no text");
    text.trim_start_matches("\r\n").trim_start_matches('\n')
}

#[given(regex = "^`(.+)` has (?:released|replaced) `(v[0-9.]+)` (?:with|by) the files:$")]
fn has_released(world: &mut World, repository: String, tag: String, step: &Step) {
    let file = |row: &Vec<String>| {
        let text = row[1].replace("<my system>", MY_SYSTEM);
        let text = text.replace("<my other C library>", &with_other_c_library());
        (row[0].clone(), text)
    };
    let files = rows(step).iter().map(file).collect();
    release(world, &repository, &tag, files);
}

/// Nearly every package has an `init.luau`, and a scenario says only what matters to it.
fn release(world: &mut World, repository: &str, tag: &str, mut files: Vec<(String, String)>) {
    if files.iter().all(|(path, _)| !path.ends_with("init.luau")) {
        files.push(("init.luau".to_owned(), "return nil".to_owned()));
    }
    world.github.release(repository, tag, &files);
}

fn release_types(world: &mut World, repository: &str, neoc: &str) {
    let manifest = format!("return {{ package = {{ name = \"rust\", version = \"{neoc}\" }} }}");
    let types = fs::read_to_string(TYPES_OF_STD).unwrap();
    let files = [
        (MANIFEST.to_owned(), manifest),
        ("std.luau".to_owned(), types),
    ];
    world
        .github
        .release(repository, &format!("v{neoc}"), &files);
}

#[given(regex = "^`(.+)` has released the Luau types of `@rust/std` for my `neoc`$")]
fn has_released_types(world: &mut World, repository: String) {
    release_types(world, &repository, MY_NEOC);
}

#[given("the Luau types of `@rust/std` are installed in my project")]
fn types_are_installed(world: &mut World) {
    release_types(world, "example/rust-types", MY_NEOC);
    i_ran(world, "install example/rust-types".to_owned());
}

#[given("my project has the Luau types of `@rust/std` for another version of `neoc`")]
fn has_types_for_another_neoc(world: &mut World) {
    release_types(world, "example/rust-types", OTHER_NEOC);
    i_ran(world, format!("install example/rust-types@v{OTHER_NEOC}"));
}

/// The entry in a manifest for `example/pears@v1.2.0`.
fn dependency(name: &str, release: &str) -> String {
    let (repository, tag) = release.split_once('@').unwrap();
    format!(
        "{name} = {{ rev = \"{tag}\", source = \"https://github.com/{repository}\", sourceKind = \"github\" }}"
    )
}

/// The package calls the other one by the name of its repository.
#[given(regex = "^`([^`]+)` has released `([^`]+)`, which uses `([^`]+)`(?:, with the files:)?$")]
fn has_released_with_dependency(
    world: &mut World,
    repository: String,
    tag: String,
    used: String,
    step: &Step,
) {
    let name = |repository: &str| repository.rsplit('/').next().unwrap().to_owned();
    let manifest = format!(
        "return {{ package = {{ name = \"{}\", version = \"1.0.0\", dependencies = {{ {} }} }} }}",
        name(&repository),
        dependency(&name(used.split('@').next().unwrap()), &used)
    );
    let mut files = vec![(MANIFEST.to_owned(), manifest)];
    let table = step.table.iter().flat_map(|table| &table.rows);
    files.extend(table.map(|row| (row[0].clone(), row[1].clone())));
    release(world, &repository, &tag, files);
}

#[given(regex = "^`(.+)` has released `(.+)` with a file that loads ([0-9]+) unknown names$")]
fn has_released_with_unknown_names(world: &mut World, repository: String, tag: String, count: u32) {
    let load = |number| format!("require(\"@unknown{number}\"),");
    let loads: String = (0..count).map(load).collect();
    let script = format!("return {{ {loads} }}");
    release(
        world,
        &repository,
        &tag,
        vec![("many.luau".to_owned(), script)],
    );
}

#[given(regex = "^`(.+)` has released `(.+)`, which asks for ([0-9]+) modules$")]
fn has_released_with_requests(world: &mut World, repository: String, tag: String, count: u32) {
    let modules: Vec<_> = (1..=count)
        .map(|number| format!("\"module{number}\""))
        .collect();
    let requests = format!("{{ \"allow\": [{}] }}", modules.join(", "));
    let files = vec![("neoc.json".to_owned(), requests)];
    release(world, &repository, &tag, files);
}

/// Changes the version if the project uses that already.
#[given(regex = "^my project uses `(.+)` as `(.+)`$")]
fn my_project_uses(world: &mut World, used: String, name: String) {
    let path = world.project.path().join(MANIFEST);
    let old = fs::read_to_string(&path).unwrap_or_default();
    let start = format!("{name} =");
    let is_entry =
        |line: &&str| line.contains("sourceKind") && !line.trim_start().starts_with(&start);
    let mut entries: Vec<_> = old.lines().filter(is_entry).map(str::to_owned).collect();
    entries.push(format!("{},", dependency(&name, &used)));
    let entries = entries.join("\n");
    let text = format!(
        "return {{ package = {{ name = \"shop\", version = \"1.0.0\", dependencies = {{\n{entries}\n}} }} }}\n"
    );
    fs::write(path, text).unwrap();
}

#[given(regex = "^I deleted the line with \"(.+)\" in `(.+)`$")]
fn i_deleted_the_line(world: &mut World, part: String, file: String) {
    let part = world.fill_in(&part);
    let content = world.read(&file);
    let mut lines: Vec<_> = content.split_inclusive('\n').collect();
    lines.retain(|line| !line.contains(&part));
    assert!(lines.len() < content.lines().count(), "{content}");
    fs::write(world.path(&file), lines.concat()).unwrap();
}

#[given(regex = "^`(.+)` has released `(.+)` with only the file `(.+)`$")]
fn has_released_only(world: &mut World, repository: String, tag: String, file: String) {
    let files = [(file, String::new())];
    world.github.release(&repository, &tag, &files);
}

#[given(regex = "^`(.+)` has released `(.+)`, `(.+)` and `([^`]+)`$")]
fn has_released_several(world: &mut World, repository: String, a: String, b: String, c: String) {
    for tag in [a, b, c] {
        let files = [("init.luau".to_owned(), format!("return \"{tag}\""))];
        world.github.release(&repository, &tag, &files);
    }
}

/// The files that a release has for them.
fn native_modules() -> [(String, Vec<u8>); 2] {
    release_files_of(&format!("debug/examples/{DLL_PREFIX}pears{DLL_SUFFIX}"))
}

/// The library for my system is this file in `TARGET`.
fn release_files_of(library: &str) -> [(String, Vec<u8>); 2] {
    let mine = fs::read(Path::new(TARGET).join(library)).unwrap();
    [
        (format!("native-{MY_SYSTEM}{DLL_SUFFIX}"), mine),
        (format!("native-{OTHER_SYSTEM}.so"), b"for the other".into()),
    ]
}

/// The system that differs from mine in its C library only. Only Linux has one.
fn with_other_c_library() -> String {
    match MY_SYSTEM.strip_suffix("-gnu") {
        Some(system) => format!("{system}-musl"),
        None => MY_SYSTEM.replace("-musl", "-gnu"),
    }
}

#[given(
    regex = "^the release `(.+)` of `(.+)` has a native module for the system with the other C library only$"
)]
fn has_other_c_library(world: &mut World, tag: String, repository: String) {
    let name = format!("native-{}.so", with_other_c_library());
    let modules = [(name, b"for the other".to_vec())];
    world
        .github
        .add_assets(&repository, &tag, &modules, <[u8]>::to_vec);
}

/// The crate is `orchard`, and `orchard-native` has what the bindgen has made of it.
#[given(
    regex = "^`(.+)` has released `(.+)` with the native module that `module-bindgen` has made of a crate$"
)]
fn has_released_generated_module(world: &mut World, repository: String, tag: String) {
    let name = repository.rsplit('/').next().unwrap();
    let manifest = format!(
        "return {{ package = {{ name = \"{name}\" }}, native = {{ systems = {{ \"{MY_SYSTEM}\", \"{OTHER_SYSTEM}\" }}, needs = {{ {NEEDS_OF_ORCHARD} }} }} }}"
    );
    let types = fs::read_to_string(TYPES_OF_ORCHARD).unwrap();
    let files = [
        (
            "init.luau",
            include_str!("../../../orchard-native/init.luau").to_owned(),
        ),
        ("native.luau", types),
        (MANIFEST, manifest),
    ];
    let files = files.map(|(path, text)| (path.to_owned(), text));
    release(world, &repository, &tag, files.into());
    let library = format!("debug/{DLL_PREFIX}orchard_native{DLL_SUFFIX}");
    let modules = release_files_of(&library);
    world
        .github
        .add_assets(&repository, &tag, &modules, <[u8]>::to_vec);
}

/// The example `pears` of `neoc-module` is that native module.
#[given("its function `count` returns 3")]
fn its_function(_: &mut World) {}

#[given(regex = "^the release `(.+)` of `(.+)` has native modules for all its systems$")]
fn has_native_modules(world: &mut World, tag: String, repository: String) {
    let modules = native_modules();
    world
        .github
        .add_assets(&repository, &tag, &modules, <[u8]>::to_vec);
}

#[given(
    regex = "^the release `(.+)` of `(.+)` has native modules that do not match their checksums$"
)]
fn has_native_modules_with_wrong_checksums(world: &mut World, tag: String, repository: String) {
    let modules = native_modules();
    let other_content = |_: &[u8]| b"something else".to_vec();
    world
        .github
        .add_assets(&repository, &tag, &modules, other_content);
}

/// With `count`, as the example `pears` of `neoc-module` has it.
#[given(regex = "^`(.+)` has released `(.+)` with a native module that needs `(.+)`$")]
fn has_released_with_needs(world: &mut World, repository: String, tag: String, needs: String) {
    let manifest = format!(
        "return {{ package = {{ name = \"pears\" }}, native = {{ systems = {{ \"{MY_SYSTEM}\", \"{OTHER_SYSTEM}\" }}, needs = {needs} }} }}"
    );
    let files = [
        ("init.luau", "return require(\"@self/native\")".to_owned()),
        (
            "native.luau",
            "return (nil :: any) :: { count: () -> number }".to_owned(),
        ),
        (MANIFEST, manifest),
    ];
    let files = files.map(|(path, text)| (path.to_owned(), text));
    release(world, &repository, &tag, files.into());
    has_native_modules(world, tag, repository);
}

#[then("the server was asked for a native module")]
fn was_asked_for_library(world: &mut World) {
    assert!(world.github.was_asked_for("/native-"), "{world:?}");
}

#[then("the server was not asked for a native module")]
fn was_not_asked_for_library(world: &mut World) {
    assert!(!world.github.was_asked_for("/native-"), "{world:?}");
}

#[then("the server was not asked for anything")]
fn was_not_asked(world: &mut World) {
    assert!(!world.github.was_asked_for(""), "{world:?}");
}

/// As the table of a step has them.
fn files_of(world: &World, step: &Step) -> Vec<(String, String)> {
    let file = |row: &Vec<String>| (row[0].clone(), world.fill_in(&row[1]));
    rows(step).iter().map(file).collect()
}

#[given(regex = "^a folder `(.+)` with the files:$")]
fn a_folder(world: &mut World, folder: String, step: &Step) {
    let folder = world.path(&folder);
    fs::create_dir_all(&folder).unwrap();
    for (path, content) in files_of(world, step) {
        fs::write(folder.join(path), content).unwrap();
    }
}

#[cfg(unix)]
#[given(regex = "^two files in `(.+)` whose names are not Unicode$")]
fn files_with_odd_names(world: &mut World, folder: String) {
    for name in [b"a\xff.luau", b"a\xfe.luau"] {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let file = world.path(&folder).join(OsStr::from_bytes(name));
        fs::write(file, "return 1").unwrap();
    }
}

#[cfg(unix)]
#[given(regex = "^a link `(.+)` to `(.+)`$")]
fn a_link(world: &mut World, link: String, target: String) {
    std::os::unix::fs::symlink(target, world.path(&link)).unwrap();
}

#[given(regex = "^an archive `(.+)` with the files:$")]
fn an_archive(world: &mut World, file: String, step: &Step) {
    fs::write(world.path(&file), archive(&files_of(world, step))).unwrap();
}

#[given(regex = "^the server has an archive `(.+)` with the files:$")]
fn the_server_has(world: &mut World, file: String, step: &Step) {
    let content = archive(&files_of(world, step));
    world.github.serve(&format!("/{file}"), content);
}

#[given(regex = "^the Git repository `(.+)` has the tag `(.+)` with the files:$")]
fn the_repository_has(world: &mut World, repository: String, tag: String, step: &Step) {
    let files = files_of(world, step);
    for (path, content) in world.repositories.commit(&repository, &tag, &files) {
        world.github.serve(&path, content);
    }
}

#[given(regex = "^a file `(.+)` containing:$")]
fn a_file(world: &mut World, file: String, step: &Step) {
    fs::write(world.path(&file), text(step)).unwrap();
}

#[given("nothing has changed")]
fn nothing_has_changed(_: &mut World) {}

#[given(regex = "^I deleted `(.+)`$")]
fn i_deleted(world: &mut World, file: String) {
    let path = world.path(&file);
    if path.is_dir() {
        fs::remove_dir_all(path).unwrap();
    } else {
        fs::remove_file(path).unwrap();
    }
}

#[given(regex = "^`(.+)` has lost everything from \"(.+)\" on$")]
fn has_lost(world: &mut World, file: String, start: String) {
    let content = world.read(&file);
    let (rest, _) = content.split_once(&start).expect(&content);
    fs::write(world.path(&file), rest).unwrap();
}

/// So that no folder can have this name.
#[given(regex = "^a file `(.+)` in the way$")]
fn a_file_in_the_way(world: &mut World, file: String) {
    fs::write(world.path(&file), "").unwrap();
}

#[given("somebody else has locked my project again")]
fn somebody_else_has_locked(world: &mut World) {
    let mine = mem::replace(&mut world.project, TempDir::new().unwrap());
    let theirs = world.project.path().to_owned();
    fs::copy(mine.path().join(MANIFEST), theirs.join(MANIFEST)).unwrap();
    i_ran(world, "install".to_owned());
    fs::copy(theirs.join("neoc.lock"), mine.path().join("neoc.lock")).unwrap();
    world.project = mine;
}

#[given("GitHub cannot be reached")]
fn github_is_gone(world: &mut World) {
    // Nothing listens there.
    world.url = "http://127.0.0.1:1".to_owned();
}

#[given(regex = "^I ran `neoc (install.*)`$")]
fn i_ran(world: &mut World, arguments: String) {
    world.run(&arguments);
    assert!(world.output().status.success(), "{world:?}");
}

#[when(regex = "^I run `neoc ([^`]+)` and `neoc ([^`]+)` at the same time$")]
fn i_run_both(world: &mut World, one: String, other: String) {
    let start = |arguments: String| {
        let mut command = world.command(&arguments);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        (arguments, command.spawn().unwrap())
    };
    let started = [one, other].map(start);
    world.at_once = started
        .map(|(arguments, program)| (arguments, program.wait_with_output().unwrap()))
        .into();
}

/// Both succeed if one ends before the other reads the project. The project must be the same either way.
#[when(regex = "^I run the one again that says \"(.+)\"$")]
fn i_run_the_one_again(world: &mut World, reason: String) {
    for (arguments, output) in mem::take(&mut world.at_once) {
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains(&reason), "{stderr}");
            i_ran(world, arguments);
        }
    }
}

#[when(regex = "^I run `neoc ([^`]+)`$")]
fn i_run(world: &mut World, arguments: String) {
    world.run(&arguments);
}

/// As a host does that has these aliases.
#[when(regex = "^a host that reserves \"([^\"]*)\" runs `neoc install ?([^`]*)`$")]
fn a_host_runs(world: &mut World, reserved: String, arguments: String) {
    world.run_installer(&[installer::RESERVED_ALIASES, &reserved], &arguments);
}

#[given(regex = "^a host that reserves \"([^\"]*)\" ran `neoc install ?([^`]*)`$")]
fn a_host_ran(world: &mut World, reserved: String, arguments: String) {
    a_host_runs(world, reserved, arguments);
    assert!(world.output().status.success(), "{world:?}");
}

/// As a host does that has only these for native modules, such as an older one.
#[when(regex = "^a host that offers \"([^\"]*)\" to native modules runs `neoc install ?([^`]*)`$")]
fn a_host_offers(world: &mut World, offered: String, arguments: String) {
    let options = [
        installer::RESERVED_ALIASES,
        installer::NEOC_ALIASES,
        installer::NATIVE_CAPABILITIES,
        &offered,
    ];
    world.run_installer(&options, &arguments);
}

#[when("I run `neoc-install`")]
fn i_run_the_installer(world: &mut World) {
    world.run_installer(&[], "");
}

#[when("I run the command that `neoc install` points out")]
fn i_run_what_it_points_out(world: &mut World) {
    world.run("install");
    let stderr = world.stderr();
    let (_, command) = stderr.split_once("Run `neoc ").expect(&stderr);
    let (arguments, _) = command.split_once('`').unwrap();
    world.run(arguments);
}

#[when(regex = "^I run `neoc ([^`]+)` in `(.+)`$")]
fn i_run_in(world: &mut World, arguments: String, folder: String) {
    world.run_in(&folder, &arguments);
}

#[when(regex = "^I check `(.+)` with Luau's type checker$")]
fn i_check(world: &mut World, script: String) {
    let checker = Path::new(TARGET).join(format!("debug/luau-analyze{EXE_SUFFIX}"));
    let mut command = Command::new(checker);
    command.arg(script).current_dir(world.project.path());
    world.output = Some(command.output().unwrap());
}

#[when("somebody else checks out my project and runs `neoc install`")]
fn somebody_else_runs(world: &mut World) {
    let other = TempDir::new().unwrap();
    for file in [MANIFEST, "neoc.lock", ".luaurc"] {
        fs::copy(world.path(file), other.path().join(file)).unwrap();
    }
    world.project = other;
    world.run("install");
}

#[then(regex = "^it exits with status ([0-9]+)$")]
fn exits_with(world: &mut World, status: i32) {
    assert_eq!(world.output().status.code(), Some(status), "{world:?}");
}

/// A step is one line, so it writes these as Rust does.
fn with_escapes(text: &str) -> String {
    text.replace("\\n", "\n").replace("\\t", "\t")
}

#[then(regex = "^stdout is \"(.+)\"$")]
fn stdout_is(world: &mut World, expected: String) {
    let expected = world.fill_in(&with_escapes(&expected));
    assert_eq!(world.stdout().trim_end(), expected, "{world:?}");
}

#[then(regex = "^it prints a line containing \"(.+)\"$")]
fn prints_a_line_containing(world: &mut World, expected: String) {
    let expected = world.fill_in(&expected);
    let stdout = world.stdout();
    assert!(
        stdout.lines().any(|line| line.contains(&expected)),
        "{world:?}"
    );
}

#[then(regex = "^stdout has ([0-9]+) lines containing \"(.+)\"$")]
fn stdout_has_lines_containing(world: &mut World, count: usize, expected: String) {
    let stdout = world.stdout();
    let lines = stdout.lines().filter(|line| line.contains(&expected));
    assert_eq!(lines.count(), count, "{world:?}");
}

#[then(regex = "^it reports only line ([0-9]+), with \"(.+)\"$")]
fn reports_only(world: &mut World, line: u32, reason: String) {
    let output = [world.stdout(), world.stderr()].concat();
    let reports: Vec<_> = output
        .lines()
        .filter(|report| report.contains("main.luau("))
        .collect();
    let [report] = reports.as_slice() else {
        panic!("{output}");
    };
    let is_there = report.contains(&format!("main.luau({line},"));
    assert!(is_there && report.contains(&reason), "{output}");
}

#[then("stdout is empty")]
fn stdout_is_empty(world: &mut World) {
    assert_eq!(world.stdout(), "");
}

/// A program that does not outlive the test.
#[cfg(unix)]
struct Running(Child);

#[cfg(unix)]
impl Running {
    /// Asks until there is an answer. Fails with what the program has said if that takes too long.
    fn wait_until<T>(&mut self, event: &str, mut ask: impl FnMut(&mut Child) -> Option<T>) -> T {
        const LONGEST_WAIT: Duration = Duration::from_secs(10);

        let start = Instant::now();
        loop {
            if let Some(answer) = ask(&mut self.0) {
                return answer;
            }
            if start.elapsed() >= LONGEST_WAIT {
                self.0.kill().unwrap();
                let mut said = String::new();
                let stderr = self.0.stderr.as_mut().unwrap();
                stderr.read_to_string(&mut said).unwrap();
                panic!("no sign that it {event}: {said}");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(unix)]
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
#[when(regex = "^I send `(SIGINT|SIGTERM)` to `neoc ([^`]+)` while the server does not answer$")]
fn interrupt(world: &mut World, signal: String, arguments: String) {
    // Takes the connection and says nothing.
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    world.url = format!("http://{}", server.local_addr().unwrap());
    let mut command = world.command(&arguments);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut neoc = Running(command.spawn().unwrap());
    server.set_nonblocking(true).unwrap();
    let connection = neoc.wait_until("connects", |_| match server.accept() {
        Ok((connection, _)) => Some(connection),
        Err(error) if error.kind() == ErrorKind::WouldBlock => None,
        Err(error) => panic!("{error}"),
    });
    connection.set_nonblocking(false).unwrap();
    let name = signal.strip_prefix("SIG").unwrap();
    let kill = format!("kill -{name} {}", neoc.0.id());
    assert!(
        Command::new("sh")
            .args(["-c", &kill])
            .status()
            .unwrap()
            .success()
    );
    let status = neoc.wait_until("ends", |neoc| neoc.try_wait().unwrap());
    world.output = Some(Output {
        status,
        stdout: Vec::new(),
        stderr: Vec::new(),
    });
    world.connection = Some(connection);
}

#[cfg(unix)]
#[then(regex = "^`(SIGINT|SIGTERM)` has ended it$")]
fn was_ended_by(world: &mut World, signal: String) {
    let number = if signal == "SIGINT" { 2 } else { 15 };
    let ended_by = std::os::unix::process::ExitStatusExt::signal(&world.output().status);
    assert_eq!(ended_by, Some(number), "{world:?}");
}

/// So no program is left that has it open.
#[cfg(unix)]
#[then("the server's connection is closed")]
fn connection_is_closed(world: &mut World) {
    let mut connection = world.connection.take().expect("there is none");
    let wait = Some(Duration::from_secs(5));
    connection.set_read_timeout(wait).unwrap();
    // What it has sent, and then the end. A reset is an end too.
    let result = connection.read_to_end(&mut Vec::new());
    let goes_on = result.is_err_and(|error| error.kind() != ErrorKind::ConnectionReset);
    assert!(!goes_on, "a program still has it open");
}

#[then(regex = "^stderr does not contain \"(.+)\"$")]
fn stderr_does_not_contain(world: &mut World, text: String) {
    let stderr = world.stderr();
    assert!(!stderr.contains(&text), "{stderr}");
}

#[then("stderr is empty")]
fn stderr_is_empty(world: &mut World) {
    assert_eq!(world.stderr(), "");
}

#[then("stderr names both versions")]
fn stderr_names_both_versions(world: &mut World) {
    let stderr = world.stderr();
    let names = |version| stderr.contains(&format!("neoc {version}"));
    assert!(names(MY_NEOC) && names(OTHER_NEOC), "{stderr}");
}

#[then("`@rust` has the types of `@rust/std`")]
fn has_types(world: &mut World) {
    assert!(world.output().status.success(), "{world:?}");
    let types = fs::read(world.follow("", "rust").join("std.luau")).unwrap();
    assert!(types == fs::read(TYPES_OF_STD).unwrap());
}

#[then(regex = "^stderr contains \"(.+)\"$")]
fn stderr_contains(world: &mut World, expected: String) {
    let stderr = String::from_utf8_lossy(&world.output().stderr);
    let expected = world.fill_in(&expected);
    assert!(stderr.contains(&expected), "{stderr}");
}

#[then(regex = "^`([^`]+)` is:$")]
fn file_is(world: &mut World, file: String, step: &Step) {
    assert_eq!(world.read(&file).trim_end(), text(step).trim_end());
}

#[then(regex = "^`([^`]+)` contains \"(.+)\"$")]
fn file_contains(world: &mut World, file: String, expected: String) {
    let content = world.read(&file);
    let expected = world.fill_in(&expected);
    assert!(content.contains(&expected), "{content}");
}

#[then(regex = "^`([^`]+)` does not contain \"(.+)\"$")]
fn file_does_not_contain(world: &mut World, file: String, unexpected: String) {
    let content = world.read(&file);
    assert!(!content.contains(&unexpected), "{content}");
}

/// The one of the package's author, next to its other files.
fn settings_of(package: &str) -> String {
    let (repository, _) = package.split_once('@').unwrap();
    let (_, name) = repository.split_once('/').unwrap();
    format!("{}/{name}/.luaurc", folder_of(package))
}

#[then(regex = "^the `.luaurc` of `(.+)` contains \"(.+)\"$")]
fn settings_contain(world: &mut World, package: String, expected: String) {
    file_contains(world, settings_of(&package), expected);
}

#[then(regex = "^the `.luaurc` of `(.+)` does not contain \"(.+)\"$")]
fn settings_do_not_contain(world: &mut World, package: String, unexpected: String) {
    file_does_not_contain(world, settings_of(&package), unexpected);
}

#[then(regex = "^`@([^`]+)` has the entry \"(.+)\"$")]
fn alias_is(world: &mut World, alias: String, content: String) {
    assert!(world.output().status.success(), "{world:?}");
    let file = world.follow("", &alias).join("init.luau");
    assert_eq!(fs::read_to_string(file).unwrap(), content);
}

#[then(regex = "^in `(.+)`, `@(.+)` has the entry \"(.+)\"$")]
fn alias_in_package_is(world: &mut World, package: String, alias: String, content: String) {
    assert!(world.output().status.success(), "{world:?}");
    let file = world.follow(&folder_of(&package), &alias);
    assert_eq!(fs::read_to_string(file.join("init.luau")).unwrap(), content);
}

#[then(regex = "^in `(.+)` there is no `@(.+)`$")]
fn alias_in_package_is_missing(world: &mut World, package: String, alias: String) {
    let settings = world.read(&format!("{}/.luaurc", folder_of(&package)));
    assert!(!settings.contains(&format!("\"{alias}\"")), "{settings}");
}

#[then(regex = "^`@(.+)` has the native module for my system next to it, and no other$")]
fn has_native_module(world: &mut World, alias: String) {
    let folder = world.follow("", &alias);
    let files = files_in(&folder);
    let native: Vec<_> = files
        .iter()
        .filter(|(path, _)| {
            let suffix = path.extension().unwrap_or_default();
            ["so", "dylib", "dll"]
                .iter()
                .any(|library| suffix == *library)
        })
        .collect();
    let [(path, content)] = native.as_slice() else {
        panic!("{native:?}");
    };
    assert_eq!(**path, folder.join(format!("native{DLL_SUFFIX}")));
    assert!(**content == native_modules()[0].1);
}

/// All packages in the project, whether something leads to them or not.
fn packages(world: &World) -> Vec<String> {
    let folder = world.project.path().join(folder_of(""));
    let mut packages = Vec::new();
    if !folder.try_exists().unwrap() {
        return packages;
    }
    for owner in fs::read_dir(&folder).unwrap() {
        for package in fs::read_dir(owner.unwrap().path()).unwrap() {
            let path = package.unwrap().path();
            let path = path.strip_prefix(&folder).unwrap().to_str().unwrap();
            packages.push(path.replace('\\', "/"));
        }
    }
    packages.sort();
    packages
}

#[then("my project has the packages:")]
fn has_packages(world: &mut World, step: &Step) {
    assert_eq!(packages(world), rows(step).concat(), "{world:?}");
}

#[then("my project has no packages")]
fn has_no_packages(world: &mut World) {
    assert_eq!(packages(world), [""; 0]);
}

#[then(regex = "^there is no `(.+)`$")]
fn there_is_no(world: &mut World, file: String) {
    assert!(!world.path(&file).exists());
}

#[then(regex = "^`([^`]+)` is as it was$")]
fn file_is_as_it_was(world: &mut World, file: String) {
    let path = world.path(&file);
    let before = world.before.get(&path).expect("it was not there");
    assert!(fs::read(path).unwrap() == *before, "{world:?}");
}

#[then("my project is as it was")]
fn is_as_it_was(world: &mut World) {
    assert_eq!(files_in(world.project.path()), world.before);
}

/// As `lute setup` puts them together. `vendor/lute/tools/luthier.luau` says which folder goes where.
#[given("my home folder has the types that `lute setup` writes")]
fn has_types_of_lute(world: &mut World) {
    let lute = Path::new(LUTE);
    let types = world.home.path().join(TYPES_OF_LUTE);
    copy_folder(&lute.join("definitions"), &types.join("lute"));
    copy_folder(&lute.join("lute/std/libs"), &types.join("std"));
    let lint = types.join("lint");
    fs::create_dir(&lint).unwrap();
    let of_lint = lute.join("lute/cli/commands/lint/types.luau");
    fs::copy(of_lint, lint.join("types.luau")).unwrap();
    fs::write(types.join(".luaurc"), settings_for_lute()).unwrap();
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let copy = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_folder(&path, &copy);
        } else {
            fs::copy(path, copy).unwrap();
        }
    }
}

/// The `.luaurc` in `vendor/lute/lute/cli/commands/lib/typedefs.luau`.
fn settings_for_lute() -> String {
    let alias = |name| format!("\"{name}\": \"~/{TYPES_OF_LUTE}/{name}\"");
    let aliases = ["lint", "lute", "std"].map(alias).join(", ");
    format!("{{ \"aliases\": {{ {aliases} }} }}")
}

#[given("a file `.luaurc` as `lute setup --with-luaurc` writes it")]
fn has_settings_for_lute(world: &mut World) {
    fs::write(world.path(".luaurc"), settings_for_lute()).unwrap();
}

#[when("I ask my editor what can follow in:")]
fn i_ask_what_can_follow(world: &mut World, step: &Step) {
    let names = world.editor().completions(text(step));
    world.told = Some(Told::Completions(names));
}

#[when("I point my editor at the cursor in:")]
fn i_point_at(world: &mut World, step: &Step) {
    let explanation = world.editor().hover(text(step));
    world.told = Some(Told::Text(explanation));
}

#[when("I ask my editor for the parameters at the cursor in:")]
fn i_ask_for_parameters(world: &mut World, step: &Step) {
    let signature = world.editor().signature(text(step));
    world.told = Some(Told::Text(signature));
}

#[when(regex = "^my editor checks `(.+)`$")]
fn my_editor_checks(world: &mut World, file: String) {
    let errors = world.editor().errors(&file, &world.read(&file));
    world.told = Some(Told::Errors(errors));
}

#[then(regex = "^it offers \"(.+)\"$")]
fn it_offers(world: &mut World, name: String) {
    let names = world.completions();
    assert!(names.contains(&name), "{names:?}");
}

#[then(regex = "^it does not offer \"(.+)\"$")]
fn it_does_not_offer(world: &mut World, name: String) {
    let names = world.completions();
    assert!(!names.contains(&name), "{names:?}");
}

#[then(regex = "^it shows \"(.+)\"$")]
fn it_shows(world: &mut World, expected: String) {
    let Some(Told::Text(shown)) = &world.told else {
        panic!("the editor was not asked for a text: {:?}", world.told);
    };
    assert!(shown.contains(&expected), "{shown}");
}

#[then("it finds no mistake")]
fn it_finds_no_mistake(world: &mut World) {
    assert_eq!(world.errors(), []);
}

/// The server may report one mistake twice, for ranges that overlap.
#[then(regex = "^it reports a mistake only in line ([0-9]+), with \"(.+)\"$")]
fn it_reports_a_mistake(world: &mut World, line: u64, message: String) {
    let errors = world.errors();
    assert!(errors.iter().all(|(other, _)| *other == line), "{errors:?}");
    let is_there = errors.iter().any(|(_, error)| error.contains(&message));
    assert!(is_there, "{errors:?}");
}

fn build_programs() {
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--package",
            "neoc-cli",
            "--package",
            "neoc-install",
            "--package",
            "neoc-module",
            "--package",
            "luau-analyze",
            "--package",
            "orchard-native",
        ])
        .args([
            "--bins",
            "--lib",
            "--example",
            "pears",
            "--target-dir",
            TARGET,
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .unwrap();
    assert!(status.success(), "the programs did not build");
}

fn main() {
    build_programs();
    let mut options = cli::Opts::<_, _, _, cli::Empty>::parsed();
    // Cucumber would take a name in place of the filter below, and run what is not built or not tested here.
    let name = options.re_filter.take();
    let has_name = move |other: &str| name.as_ref().is_none_or(|name| name.is_match(other));
    let run = World::cucumber()
        .fail_on_skipped()
        .with_cli(options)
        // `crates/neoc-cli/tests/features.rs` runs the other scenarios.
        .filter_run(FEATURES, move |feature, rule, scenario| {
            let rule = rule.iter().flat_map(|rule| &rule.tags);
            let tags = rule.chain(&feature.tags).chain(&scenario.tags);
            let has_tag = |tag| tags.clone().any(|other| other == tag);
            // Windows lets not everyone make a link, and macOS refuses names that are not Unicode.
            let is_possible = (cfg!(unix) || !has_tag("unix"))
                && (cfg!(target_os = "linux") || !has_tag("linux"));
            has_tag("neoc-install") && !has_tag("next") && is_possible && has_name(&scenario.name)
        });
    let result = futures::executor::block_on(run);
    assert!(!result.execution_has_failed(), "the spec is not met");
    assert!(result.passed_steps() > 0, "no scenario ran");
}
