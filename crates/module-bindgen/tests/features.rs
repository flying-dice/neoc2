//! Runs the features of the module bindgen from outside, as a developer would run it.

// Without rustc's libraries, this test cannot use the library of the bindgen.
#[path = "../src/cargo.rs"]
#[allow(dead_code, reason = "only the program needs all of it")]
mod cargo;
mod common;

use std::{
    collections::HashMap,
    env::{
        self,
        consts::{DLL_EXTENSION, DLL_PREFIX, DLL_SUFFIX},
    },
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::LazyLock,
};

use cucumber::{World as _, cli, gherkin::Step, given, then, when, writer::Stats as _};
use tempfile::TempDir;

use common::{LUAU_VM, SYSROOT, ask, ask_for_types, check_types, compile, install_types, rustc};

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../requirements/features");
const RESULTS: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/results");
/// All packages are built here, so that cargo builds Luau only once for them. It lies where cargo puts results
/// for the system if its settings name `RESULTS` for them, which is the hardest case for the bindgen.
const TARGET: &str = concat!(
    env!("CARGO_TARGET_TMPDIR"),
    "/results/",
    env!("SYSTEM"),
    "/packages"
);
/// The same in every scenario, since no crate of a scenario changes them. rustc needs many seconds for them.
static STD_TYPES: LazyLock<Output> = LazyLock::new(|| ask_for_types("std", &LUAU_VM));
/// Cargo's setting `build.rustc`.
const CARGO_BUILD_RUSTC: &str = "CARGO_BUILD_RUSTC";

#[derive(Debug, cucumber::World)]
#[world(init = Self::new)]
struct World {
    dir: TempDir,
    /// For rustc, to find the crates that have another name for others.
    renamed: Vec<String>,
    /// Other programs and folders for cargo, by the variable that names each.
    settings: HashMap<&'static str, PathBuf>,
    output: Option<Output>,
}

impl World {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
            renamed: Vec::new(),
            settings: HashMap::new(),
            output: None,
        }
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.dir.path().join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn append(&self, file: &str, text: &str) {
        let before = fs::read_to_string(self.dir.path().join(file)).unwrap();
        self.write(file, &(before + text));
    }

    /// With a library that has nothing in it.
    fn write_package(&self, folder: &str, manifest: &str) {
        self.write(&format!("{folder}/Cargo.toml"), manifest);
        self.write(&format!("{folder}/src/lib.rs"), "");
    }

    /// Cargo takes the crates of the registry `other` from a folder, which can have one of several forms.
    fn write_registry(&self, form: &str, folder: &str) {
        let settings = format!(
            "[registries.other]\nindex = 'https://example.com'\n\
             [source.other]\nregistry = 'https://example.com'\nreplace-with = 'folder'\n\
             [source.folder]\n{form} = '../{folder}'\n"
        );
        self.append("package/.cargo/config.toml", &settings);
    }

    /// For a folder of the form `directory`, where cargo wants to have the checksums of the files too.
    fn write_crate_of_registry(&self, folder: &str, manifest: &str) {
        self.write_package(folder, manifest);
        self.write(
            &format!("{folder}/.cargo-checksum.json"),
            r#"{"files": {}}"#,
        );
    }

    fn source(&self, name: &str) -> PathBuf {
        self.dir.path().join(name).with_extension("rs")
    }

    fn library(&self, name: &str) -> PathBuf {
        self.dir.path().join(format!("lib{name}.rlib"))
    }

    fn compile(&self, name: &str, step: &Step, arguments: &[String]) {
        let source = step.docstring().expect("the step has no text");
        self.write(&format!("{name}.rs"), source);
        compile(&self.source(name), self.dir.path(), arguments);
    }

    fn ask(&mut self, name: &str, more: &[String]) {
        self.output = Some(ask(name, &self.with_its_crates(more)));
    }

    fn ask_for_types(&mut self, name: &str) {
        self.output = Some(if name == "std" {
            STD_TYPES.clone()
        } else {
            ask_for_types(name, &self.with_its_crates(&LUAU_VM))
        });
    }

    /// The arguments for rustc, and where it finds the crates of the scenario.
    fn with_its_crates(&self, arguments: &[String]) -> Vec<String> {
        let folder = format!("-L{}", self.dir.path().display());
        [&[folder], arguments].concat()
    }

    fn output(&self) -> &Output {
        self.output.as_ref().expect("nothing was run")
    }

    /// The report or the types.
    fn printed(&self) -> &str {
        assert!(self.output().status.success(), "{self:?}");
        str::from_utf8(&self.output().stdout).unwrap()
    }
}

// The name gets into the paths of files, so it can only be a name.
#[given(regex = r"^a Rust crate `(\w+)` containing:$")]
fn a_crate(world: &mut World, name: String, step: &Step) {
    world.compile(&name, step, &world.renamed);
}

/// Only cargo builds it, for a package: it uses a crate that rustc does not find on its own.
#[given(regex = r"^a Rust crate `(\w+)` that uses `neoc-module`, containing:$")]
fn a_crate_with_neoc_module(world: &mut World, name: String, step: &Step) {
    let source = step.docstring().expect("the step has no text");
    world.write(&format!("{name}.rs"), source);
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

#[given(regex = r"^a package that uses `(\w+)` and `luau-vm`$")]
fn a_package(world: &mut World, name: String) {
    a_package_with_another_name(world, name.clone(), name);
}

#[given(regex = r"^a package that uses `(\w+)` as `([\w-]+)`, and `luau-vm`$")]
fn a_package_with_another_name(world: &mut World, name: String, renamed: String) {
    let library = format!("{}[lib]\npath = '../{name}.rs'\n", manifest(&name));
    world.write("used/Cargo.toml", &library);
    let dependency = format!("{renamed} = {{ package = '{name}', path = '../used' }}\n");
    world.write_package("package", &manifest_of_uses(&[], &dependency));
    // With the same versions, cargo has nothing to download.
    let versions = fs::read_to_string(format!("{REPOSITORY}/Cargo.lock")).unwrap();
    world.write("package/Cargo.lock", &versions);
    world.write("package/.cargo/config.toml", "[net]\noffline = true\n");
}

#[given(regex = r"^a package that uses `(\w+)`, `luau-vm` and `neoc-module`$")]
fn a_package_with_neoc_module(world: &mut World, name: String) {
    a_package(world, name);
    let neoc_module = format!("{REPOSITORY}/crates/neoc-module");
    let dependency = format!("neoc-module = {{ path = {neoc_module:?} }}\n");
    world.append("package/Cargo.toml", &dependency);
}

/// The crate that the package uses has `neoc-module` too.
#[given(regex = r"^the dependencies of `\w+` have `neoc-module`$")]
fn a_crate_that_depends_on_neoc_module(world: &mut World) {
    let neoc_module = format!("{REPOSITORY}/crates/neoc-module");
    let dependency = format!("[dependencies]\nneoc-module = {{ path = {neoc_module:?} }}\n");
    world.append("used/Cargo.toml", &dependency);
}

#[given(
    regex = r"^a package that uses `(\w+)`, `luau-vm` and `neoc-module` with its feature `async`$"
)]
fn a_package_with_async_neoc_module(world: &mut World, name: String) {
    a_package_with_neoc_module(world, name);
    // Of the dependency that the step above has added last.
    let manifest = "package/Cargo.toml";
    let without = fs::read_to_string(world.dir.path().join(manifest)).unwrap();
    let without = without
        .strip_suffix(" }\n")
        .expect("it ends with the dependency");
    world.write(manifest, &format!("{without}, features = ['async'] }}\n"));
}

/// Before the dependencies, since a later step adds one at the end of the file. In place of what an earlier step left
/// out.
#[given("the package leaves out:")]
fn a_package_that_leaves_out(world: &mut World, step: &Step) {
    let tables = step.docstring().expect("the step has no text").trim();
    let manifest = "package/Cargo.toml";
    let before = fs::read_to_string(world.dir.path().join(manifest)).unwrap();
    let (before, dependencies) = before.split_once("[dependencies]\n").unwrap();
    let before = before
        .split_once("[package.metadata.")
        .map_or(before, |(kept, _)| kept);
    let with_them = format!("{before}{tables}\n[dependencies]\n{dependencies}");
    world.write(manifest, &with_them);
}

#[given("the package gives no edition")]
fn a_package_without_an_edition(world: &mut World) {
    let manifest = "package/Cargo.toml";
    let with_one = fs::read_to_string(world.dir.path().join(manifest)).unwrap();
    world.write(manifest, &with_one.replace("edition = '2024'\n", ""));
}

#[given(regex = r"^the package has a folder `(\w+)`$")]
fn a_folder_in_the_package(world: &mut World, folder: String) {
    fs::create_dir(world.dir.path().join("package").join(folder)).unwrap();
}

/// Of a folder of the package.
fn files_in(world: &World, folder: &str) -> Vec<String> {
    let files = fs::read_dir(world.dir.path().join("package").join(folder)).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

#[then(regex = r"^it writes `(.+)`, `(.+)` and `(.+)` into `(\w+)`$")]
fn it_writes(world: &mut World, one: String, two: String, three: String, folder: String) {
    assert_eq!(world.printed(), "");
    assert_eq!(files_in(world, &folder), [one, two, three]);
}

#[then(regex = r"^the folder `(\w+)` is empty$")]
fn the_folder_is_empty(world: &mut World, folder: String) {
    assert_eq!(files_in(world, &folder), [""; 0]);
}

#[then(regex = "^it says on stderr \"(.+)\"$")]
fn it_says(world: &mut World, text: String) {
    let stderr = String::from_utf8_lossy(&world.output().stderr);
    assert!(stderr.contains(&text), "{world:?}");
}

#[then(regex = "^`(out/.+)` has the line \"(.+)\"$")]
fn a_file_has_the_line(world: &mut World, file: String, line: String) {
    let text = fs::read_to_string(world.dir.path().join("package").join(file)).unwrap();
    assert!(text.lines().any(|other| other == line), "{text}");
}

/// For a line that ends with what rustc says.
#[then(regex = "^`(out/.+)` has a line that begins with \"(.+)\"$")]
fn a_file_has_a_line_that_begins_with(world: &mut World, file: String, start: String) {
    let text = fs::read_to_string(world.dir.path().join("package").join(file)).unwrap();
    assert!(text.lines().any(|line| line.starts_with(&start)), "{text}");
}

#[then(regex = "^`(out/.+)` does not mention \"(.+)\"$")]
fn a_file_does_not_mention(world: &mut World, file: String, text: String) {
    let content = fs::read_to_string(world.dir.path().join("package").join(file)).unwrap();
    assert!(!content.contains(&text), "{content}");
}

#[then(regex = "^the package builds with `([^`]+)` as its library( for a release)?$")]
fn the_package_builds(world: &mut World, source: String, release: String) {
    let library = format!("[lib]\ncrate-type = ['cdylib']\npath = '{source}'\n");
    world.append("package/Cargo.toml", &library);
    let mut cargo = Command::new(env::var_os("CARGO").unwrap());
    cargo.args([
        "build",
        "--quiet",
        "--target",
        env!("SYSTEM"),
        "--target-dir",
        TARGET,
    ]);
    cargo.args((!release.is_empty()).then_some("--release"));
    let output = cargo.current_dir(world.dir.path().join("package")).output();
    let output = output.unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// As `neoc` would, a program loads the library from a folder beside the script, with its types. The folder is `out`.
#[when(regex = r"^the package runs `main\.luau` with `(.+)` as its native module:$")]
fn run_with_native_module(world: &mut World, step: &Step, source: String) {
    let neoc_disk = format!("{REPOSITORY}/crates/neoc-disk");
    let dependency = format!("neoc-disk = {{ path = {neoc_disk:?} }}\n");
    world.append("package/Cargo.toml", &dependency);
    the_package_builds(world, source, String::new());

    let script = step.docstring().expect("the step has no text");
    world.write("package/main.luau", script.trim_start());
    let types = fs::read_to_string(world.dir.path().join("package/out/native.luau")).unwrap();
    world.write("package/module/native.luau", &types);
    let built = format!("{TARGET}/{}/debug", env!("SYSTEM"));
    let library = Path::new(&built).join(format!("{DLL_PREFIX}uses{DLL_SUFFIX}"));
    let installed = world.dir.path().join("package/module/native");
    fs::copy(library, installed.with_extension(DLL_EXTENSION)).unwrap();
    world.write(
        "package/src/main.rs",
        include_str!("sample/native_program.rs"),
    );
    run_the_program(world);
}

/// The driver takes it in place of the one that `luau-vm` comes with. The folder is `out`.
#[when(regex = r"^I ask for a native module of `(\w+)` with that `neoc_module`$")]
fn ask_with_another_neoc_module(world: &mut World, name: String) {
    let out = world.dir.path().join("package/out");
    fs::create_dir_all(&out).unwrap();
    let others = LUAU_VM.iter();
    let others = others.filter(|argument| !argument.starts_with("--extern=neoc_module="));
    let library = world.library("neoc_module");
    let mut arguments = vec![out.to_str().unwrap().to_owned(), name];
    arguments.extend(world.with_its_crates(&others.cloned().collect::<Vec<_>>()));
    arguments.push(format!("--extern=neoc_module={}", library.display()));
    world.output = Some(ask("--native", &arguments));
}

/// Of the package that the program runs in. Other dependencies can follow.
fn manifest_of_uses(members: &[&str], dependencies: &str) -> String {
    let package = manifest("uses");
    let luau_vm = format!("{REPOSITORY}/crates/luau-vm");
    format!(
        "[workspace]\nmembers = {members:?}\n{package}[dependencies]\nluau-vm = {{ path = {luau_vm:?} }}\n{dependencies}"
    )
}

/// Other tables can follow.
fn manifest(name: &str) -> String {
    manifest_of_version("0.1.0", name)
}

fn manifest_of_version(version: &str, name: &str) -> String {
    format!("[package]\nname = '{name}'\nversion = '{version}'\nedition = '2024'\n")
}

/// It is built all the same, for a third package.
#[given(regex = r"^only another package of the workspace turns `(\w+)` on$")]
fn an_optional_crate(world: &mut World, name: String) {
    let dependencies =
        format!("{name} = {{ path = '../used', optional = true }}\nthird = {{ path = 'third' }}\n");
    let uses = manifest_of_uses(&["other"], &dependencies);
    world.write("package/Cargo.toml", &uses);
    let dependency_of_other = format!("uses = {{ path = '..', features = ['{name}'] }}");
    let dependency_of_third = format!("{name} = {{ path = '../../used' }}");
    for (package, dependency) in [
        ("other", dependency_of_other),
        ("third", dependency_of_third),
    ] {
        let manifest = manifest(package) + "[dependencies]\n" + &dependency;
        world.write_package(&format!("package/{package}"), &manifest);
    }
}

/// From another source, since cargo takes only one folder for a name and a version.
#[given(regex = r"^the package uses another `(\w+)` of the same version as `(\w+)`$")]
fn a_crate_with_the_same_name(world: &mut World, name: String, renamed: String) {
    world.write_crate_of_registry("source/other", &manifest(&name));
    world.write_registry("directory", "source");
    let dependency =
        format!("{renamed} = {{ package = '{name}', version = '0.1.0', registry = 'other' }}\n");
    world.append("package/Cargo.toml", &dependency);
}

#[given(regex = r"^there are two versions of `(\w+)`, and only the newer one has `(\w+)`$")]
fn a_crate_with_two_versions(world: &mut World, name: String, function: String) {
    for (folder, version) in [("older", "0.1.0"), ("newer", "0.1.1")] {
        let folder = format!("source/{folder}");
        world.write_crate_of_registry(&folder, &manifest_of_version(version, &name));
    }
    let source = format!("pub fn {function}() -> u32 {{ 1 }}");
    world.write("source/newer/src/lib.rs", &source);
    world.write_registry("directory", "source");
    let dependency = format!("{name} = {{ version = '0.1.0', registry = 'other' }}\n");
    world.write("package/Cargo.toml", &manifest_of_uses(&[], &dependency));
}

#[given("its settings let an unstable cargo take the older one")]
fn settings_for_older_versions(world: &mut World) {
    let settings = "[unstable]\nminimal-versions = true\n";
    world.append("package/.cargo/config.toml", settings);
}

#[given("its settings let an unstable cargo turn on what any package of the workspace does")]
fn settings_for_features_of_all_packages(world: &mut World) {
    let settings =
        "[unstable]\nfeature-unification = true\n[resolver]\nfeature-unification = 'workspace'\n";
    world.append("package/.cargo/config.toml", settings);
}

#[given(regex = r"^`\w+` is a dynamic library$")]
fn a_dynamic_library(world: &mut World) {
    // The last table there is `[lib]`.
    world.append("used/Cargo.toml", "crate-type = ['dylib']\n");
}

#[given("cargo's settings have it build in a folder among its results")]
fn a_folder_among_the_results(world: &mut World) {
    // It always builds in `TARGET`, which lies there.
    world.settings.insert("CARGO_TARGET_DIR", RESULTS.into());
}

/// Rust stable does not have this `cfg`. The crate is built all the same, for a second package.
#[given(regex = r"^the package only uses `(\w+)` where an unstable `cfg` holds$")]
fn a_crate_for_unstable_rust(world: &mut World, name: String) {
    let second =
        manifest("second") + &format!("[dependencies]\n{name} = {{ path = '../../used' }}\n");
    world.write_package("package/second", &second);
    let unstable = "[target.'cfg(target_thread_local)'.dependencies]\n";
    let dependencies =
        format!("second = {{ path = 'second' }}\n{unstable}{name} = {{ path = '../used' }}\n");
    world.write("package/Cargo.toml", &manifest_of_uses(&[], &dependencies));
}

/// Cargo knows it from a registry, but does not have its file.
#[given(regex = r"^besides `(\w+)`, its workspace uses a crate that is not on this PC$")]
fn a_crate_that_is_not_here(world: &mut World, name: String) {
    let sum = "0".repeat(64);
    let entry = format!(
        r#"{{"name":"absent","vers":"1.0.0","deps":[],"cksum":"{sum}","features":{{}},"yanked":false}}"#
    );
    world.write("registry/index/ab/se/absent", &entry);
    world.write_registry("local-registry", "registry");
    let dependency = format!("{name} = {{ path = '../used' }}\n");
    let package = manifest_of_uses(&["other"], &dependency);
    world.write("package/Cargo.toml", &package);
    let absent = "[dependencies]\nabsent = { version = '1.0.0', registry = 'other' }\n";
    world.write_package("package/other", &(manifest("other") + absent));
}

#[given("the package is a crate of macros itself")]
fn a_package_of_macros(world: &mut World) {
    world.append("package/Cargo.toml", "[lib]\nproc-macro = true\n");
}

#[given("its build script compiles")]
fn a_build_script(world: &mut World) {
    world.write("package/build.rs", "fn main() {}");
}

#[given("the package has a library and a program")]
fn a_program(world: &mut World) {
    world.write("package/src/main.rs", "fn main() {}");
}

#[given("the package has macros and a program")]
fn a_program_beside_macros(world: &mut World) {
    a_package_of_macros(world);
    a_program(world);
}

#[given("the package only has a program, which needs a feature that is off")]
fn a_package_without_anything_to_build(world: &mut World) {
    fs::remove_file(world.dir.path().join("package/src/lib.rs")).unwrap();
    world.write("package/src/main.rs", "");
    let program = "[features]\noff = []\n[[bin]]\nname = 'uses'\nrequired-features = ['off']\n";
    world.append("package/Cargo.toml", program);
}

#[given(regex = r"^`(\w+)` does not compile$")]
fn a_broken_crate(world: &mut World, name: String) {
    world.write(&format!("{name}.rs"), "mod missing;");
}

#[given("the package itself does not compile")]
fn a_broken_package(world: &mut World) {
    world.write("package/src/lib.rs", "mod bindings;");
}

#[given("its build script does not compile")]
fn a_broken_build_script(world: &mut World) {
    world.write("package/build.rs", "mod bindings;");
    // So cargo comes to the crate only after the failure.
    world.write("used/build.rs", "fn main() {}");
}

#[given(regex = r"^its build script uses `(\w+)` too, with the feature `(\w+)`$")]
fn a_crate_for_the_build_script(world: &mut World, name: String, feature: String) {
    world.append("used/Cargo.toml", &format!("[features]\n{feature} = []\n"));
    let used = format!(
        "[build-dependencies]\n{name} = {{ path = '../used', features = ['{feature}'] }}\n"
    );
    world.append("package/Cargo.toml", &used);
    world.write("package/build.rs", "fn main() {}");
}

#[given(regex = r"^its settings build it for `(.+)`$")]
fn a_package_for_another_system(world: &mut World, system: String) {
    let system = format!("[build]\ntarget = '{system}'\n");
    world.append("package/.cargo/config.toml", &system);
}

#[given(regex = r"^it uses the macro `(\w+)::(\w+)`, which prints something$")]
fn a_macro_that_prints(world: &mut World, name: String, called: String) {
    let library = format!("{}[lib]\nproc-macro = true\n", manifest(&name));
    world.write("macros/Cargo.toml", &library);
    let source = format!(
        "use proc_macro::TokenStream;\n\
         #[proc_macro]\n\
         pub fn {called}(_: TokenStream) -> TokenStream {{ println!(\"hello\"); TokenStream::new() }}"
    );
    world.write("macros/src/lib.rs", &source);
    let used = format!("{name} = {{ path = '../macros' }}\n");
    world.append("package/Cargo.toml", &used);
    world.write("package/src/lib.rs", &format!("{name}::{called}!();"));
}

#[given("a workspace without a package of its own")]
fn a_workspace(world: &mut World) {
    world.write("package/Cargo.toml", "[workspace]\nmembers = ['member']\n");
    world.write_package("package/member", &manifest("member"));
}

#[given("an empty folder")]
fn an_empty_folder(world: &mut World) {
    fs::create_dir(world.dir.path().join("package")).unwrap();
}

/// To all other questions, it gives the answers of ours.
#[given(
    regex = "^(?:cargo's settings name a|its) `(rustc|cargo)`(?: that)? answers `(.+)` with `(.+)`$"
)]
fn another_program(world: &mut World, name: String, question: String, answer: String) {
    let program = format!("other-{name}{}", env::consts::EXE_SUFFIX);
    let program = world.dir.path().join(program);
    let ours = SYSROOT.join("bin").join(&name);
    let source = format!(
        "fn main() {{
            let arguments: Vec<_> = std::env::args().skip(1).collect();
            if arguments.iter().any(|argument| argument == {question:?}) {{
                return println!(\"{{}}\", {answer:?});
            }}
            std::process::Command::new({ours:?}).args(arguments).status().unwrap();
        }}"
    );
    world.write("other.rs", &source);
    let mut rustc = rustc();
    rustc.arg(world.source("other")).arg("-o").arg(&program);
    assert!(rustc.status().unwrap().success());
    let variable = if name == "cargo" {
        "CARGO"
    } else {
        CARGO_BUILD_RUSTC
    };
    world.settings.insert(variable, program);
}

#[given(regex = r"^the package has the bindings of `(\w+)`, and offers them to scripts$")]
fn a_package_with_bindings(world: &mut World, name: String) {
    run_in_the_package(world, format!("--bindings {name}"));
    world.write("package/src/bindings.rs", world.printed());
    world.write("package/src/main.rs", include_str!("sample/program.rs"));
}

#[when(regex = r"^the package runs a script `main\.luau` containing:$")]
fn run_a_script_in_the_package(world: &mut World, step: &Step) {
    let script = step.docstring().expect("the step has no text");
    world.write("package/main.luau", script.trim_start());
    run_the_program(world);
}

/// The program of the package, `src/main.rs`.
fn run_the_program(world: &mut World) {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap());
    // Where the program with the bindings has the crates from, so they are not built again.
    cargo.args([
        "run",
        "--quiet",
        "--target",
        env!("SYSTEM"),
        "--target-dir",
        TARGET,
    ]);
    cargo.current_dir(world.dir.path().join("package"));
    world.output = Some(cargo.output().unwrap());
}

/// As in a shell, nothing says where rustc's libraries are. Cargo and rustup have told it to this test. Where
/// rustc is, only cargo's settings say, and nothing from outside changes what cargo and rustc do.
#[when(regex = "^I run `module-bindgen (.+)` in this folder$")]
fn run_in_the_package(world: &mut World, arguments: String) {
    let programs = SYSROOT.join("bin");
    let mut program = Command::new(env!("CARGO_BIN_EXE_module-bindgen"));
    for variable in ["PATH", "LD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH"] {
        let folders = env::var_os(variable).unwrap_or_default();
        let others = env::split_paths(&folders).filter(|folder| !folder.starts_with(&*SYSROOT));
        program.env(variable, env::join_paths(others).unwrap());
    }
    for (variable, _) in env::vars_os() {
        let name = variable.to_string_lossy();
        // In its home, cargo has the crates that it has downloaded. CI sets the other two: with another profile, Luau would be built twice.
        let stays = matches!(
            &*name,
            "CARGO_HOME" | "CARGO_BUILD_JOBS" | "CARGO_PROFILE_DEV_DEBUG"
        );
        if !stays && (name.starts_with("CARGO") || name.starts_with("RUST")) {
            program.env_remove(&variable);
        }
    }
    program
        .args(arguments.split_whitespace())
        .current_dir(world.dir.path().join("package"))
        .env("CARGO", programs.join("cargo"))
        .env("CARGO_TARGET_DIR", TARGET)
        // The settings in cargo's home can name another one.
        .env("CARGO_BUILD_BUILD_DIR", TARGET)
        .env(CARGO_BUILD_RUSTC, programs.join("rustc"))
        .envs(&world.settings);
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
    let report = world.printed();
    assert!(report.lines().any(|other| other == line), "{report}");
}

#[then(regex = "^the (?:report does|types do|bindings do) not mention \"(.+)\"$")]
fn it_does_not_mention(world: &mut World, text: String) {
    let printed = world.printed();
    assert!(!printed.contains(&text), "{printed}");
}

#[then("the report lists only:")]
fn the_report_lists_only(world: &mut World, step: &Step) {
    let report = world.printed();
    let listed = report.lines().filter(|line| line.starts_with("- "));
    let expected = step.docstring().expect("the step has no text").lines();
    let expected = expected.filter(|line| !line.is_empty());
    assert_eq!(listed.collect::<Vec<_>>(), expected.collect::<Vec<_>>());
}

#[when(regex = "^I ask for the Luau types of `([^`]+)`$")]
fn ask_for_the_types(world: &mut World, name: String) {
    world.ask_for_types(&name);
}

#[given(regex = "^the Luau types of `([^`]+)` are in my project$")]
fn types_in_the_project(world: &mut World, name: String) {
    world.ask_for_types(&name);
    install_types(world.dir.path(), &name, world.printed().as_bytes());
}

#[given(regex = r"^a file `(.+\.luau)` containing:$")]
fn a_script(world: &mut World, name: String, step: &Step) {
    let script = step.docstring().expect("the step has no text");
    // So that the lines count from the first one of the script.
    world.write(&name, script.trim_start());
}

#[when(regex = "^I check `(.+)` with Luau's type checker$")]
fn check_a_script(world: &mut World, script: String) {
    world.output = Some(check_types(world.dir.path(), &[&script]));
}

/// They can be deeper in the types, where a table is inside another one.
#[then("the types have the lines:")]
fn the_types_have_the_lines(world: &mut World, step: &Step) {
    let expected = step.docstring().expect("the step has no text").trim();
    let types = world.printed();
    let first = expected.lines().next().unwrap();
    let is_there = types.lines().enumerate().any(|(place, line)| {
        let before = line.strip_suffix(first);
        let Some(indentation) = before.filter(|before| before.trim().is_empty()) else {
            return false;
        };
        let mut lines = types.lines().skip(place);
        expected.lines().all(|expected| {
            let line = lines.next().and_then(|line| line.strip_prefix(indentation));
            line == Some(expected)
        })
    });
    assert!(is_there, "{types}");
}

#[then(regex = "^the types have the line \"(.+)\"$")]
fn the_types_have_the_line(world: &mut World, line: String) {
    let types = world.printed();
    assert!(types.lines().any(|other| other.trim() == line), "{types}");
}

#[then("it finds nothing")]
fn it_finds_nothing(world: &mut World) {
    let output = world.output();
    assert!(output.status.success(), "{world:?}");
    assert_eq!(output.stderr, b"", "{world:?}");
}

/// Each mistake begins with `./main.luau(3,1): `, and can have more lines.
#[then(regex = "^it reports line ([0-9]+), and no other$")]
fn it_reports_only_the_line(world: &mut World, line: usize) {
    assert_eq!(reported_lines(world), [line]);
}

#[then(regex = "^it reports the lines ([0-9, and]+), and no other$")]
fn it_reports_only_the_lines(world: &mut World, lines: String) {
    let lines = lines.split([',', ' ']).filter_map(|word| word.parse().ok());
    assert_eq!(reported_lines(world), lines.collect::<Vec<usize>>());
}

/// Those of `main.luau` with a mistake, each once. A mistake begins with `./main.luau(3,1): `, and can have more lines.
fn reported_lines(world: &World) -> Vec<usize> {
    assert_eq!(world.output().status.code(), Some(1), "{world:?}");
    let reported = str::from_utf8(&world.output().stderr).unwrap();
    assert!(reported.starts_with("./main.luau("), "{reported}");
    let mistakes = reported.lines().filter(|line| line.starts_with("./"));
    let lines = mistakes.map(|mistake| {
        let line = mistake.strip_prefix("./main.luau(").expect(mistake);
        line.split(',')
            .next()
            .and_then(|line| line.parse().ok())
            .expect(mistake)
    });
    let mut lines: Vec<usize> = lines.collect();
    lines.dedup();
    lines
}

#[then("it prints:")]
fn it_prints(world: &mut World, step: &Step) {
    let expected = step.docstring().expect("the step has no text").trim();
    let printed = world.printed().replace("\r\n", "\n");
    assert_eq!(printed.trim_end(), expected);
}

#[then(regex = "^it fails with \"(.+)\"$")]
fn it_fails_with(world: &mut World, error: String) {
    assert_eq!(world.output().status.code(), Some(1), "{world:?}");
    let stderr = String::from_utf8_lossy(&world.output().stderr);
    assert!(stderr.contains(&error), "{world:?}");
    assert_eq!(world.output().stdout, b"", "a part of a report was printed");
}

/// Every scenario has its packages in a new folder, so cargo never uses again what it built for them. The other
/// crates stay, since Luau takes minutes.
fn remove_results_of_earlier_runs() {
    let world = World::new();
    let packages = ["uses", "shop", "loud"];
    world.write(
        "Cargo.toml",
        &format!("[workspace]\nmembers = {packages:?}\n"),
    );
    for name in packages {
        world.write_package(name, &manifest(name));
    }
    let for_system = ["--target", env!("SYSTEM")];
    let for_release = ["--release", "--target", env!("SYSTEM")];
    for system in [&[][..], &for_system, &for_release] {
        let mut cargo = Command::new(env::var_os("CARGO").unwrap());
        cargo.args(["clean", "--quiet", "--offline", "--target-dir", TARGET]);
        cargo.args(packages.map(|name| format!("--package={name}")));
        cargo.args(system).env("CARGO_BUILD_BUILD_DIR", TARGET);
        let status = cargo.current_dir(world.dir.path()).status().unwrap();
        assert!(status.success(), "{cargo:?} failed");
    }
}

fn main() {
    fs::create_dir_all(RESULTS).unwrap();
    let in_use = File::create(concat!(env!("CARGO_TARGET_TMPDIR"), "/results/in-use")).unwrap();
    in_use.lock().unwrap(); // until the end, since another run would remove what this one still needs
    remove_results_of_earlier_runs();
    // Its build downloads the crates that the packages of the scenarios need too, and those are offline.
    LazyLock::force(&LUAU_VM);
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
            has_tag("module-bindgen") && !has_tag("next") && has_name(&scenario.name)
        });
    let result = futures::executor::block_on(run);
    assert!(!result.execution_has_failed(), "the spec is not met");
    assert!(result.passed_steps() > 0, "no scenario ran");
}
