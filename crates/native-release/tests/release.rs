//! Records a library that cargo has built of `orchard-native`, and stages small libraries that rustc makes here for each
//! system, to see what is refused.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use native_release::{Outcome, Package, Record, Results, THIS, asset, record, report, stage};
use neoc_module::interface::{flag, kind};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const ORCHARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../orchard-native");
const SOURCE: &str = "0123abc";
const LINUX: &str = "x86_64-unknown-linux-gnu";
const MUSL: &str = "x86_64-unknown-linux-musl";
const ARM: &str = "aarch64-unknown-linux-gnu";

fn checksum(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Those that the toolchain has a std for.
fn systems() -> BTreeSet<String> {
    let toolchain = include_str!("../../../rust-toolchain.toml");
    let (_, targets) = toolchain.split_once("targets = [").unwrap();
    let (targets, _) = targets.split_once(']').unwrap();
    let targets = targets.split('"').skip(1).step_by(2);
    targets.map(str::to_owned).collect()
}

/// A library for `system` with the symbol `symbol`, which needs a C library with the name `needed`. It has nothing else,
/// so no system's linker or C library is needed to make it.
fn library(system: &str, symbol: &str, needed: Option<&str>) -> Vec<u8> {
    let folder = TempDir::new().unwrap();
    let compile = |name: &str, symbol: &str, links: &[String]| {
        let source = format!(
            "#![no_std]\n#[unsafe(no_mangle)]\npub extern \"C\" fn {symbol}() {{}}\n\
             #[panic_handler]\nfn panic(_: &core::panic::PanicInfo) -> ! {{ loop {{}} }}\n"
        );
        let file = folder.path().join(name);
        fs::write(file.with_extension("rs"), source).unwrap();
        let mut rustc = Command::new("rustc");
        // Here, so that rustup takes the toolchain of the repository.
        rustc.current_dir(env!("CARGO_MANIFEST_DIR"));
        rustc.args([
            "--edition=2024",
            "--crate-type=cdylib",
            "--crate-name=small",
        ]);
        rustc.args(["-Cpanic=abort", "-Clinker=rust-lld", "--target", system]);
        if system.contains("windows") {
            rustc.args(["-Clink-arg=/NOENTRY", "-Clink-arg=/NODEFAULTLIB:msvcrt"]);
        }
        rustc.args(links).arg("-o").arg(&file);
        rustc.arg(file.with_extension("rs"));
        let output = rustc.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        file
    };
    // A library with that name, which the other one then names.
    let links = needed.map(|needed| {
        let stub = compile(
            "stub",
            "of_the_c_library",
            &[format!("-Clink-arg=-soname={needed}")],
        );
        [
            "-Clink-arg=--no-as-needed".to_owned(),
            format!("-Clink-arg={}", stub.display()),
        ]
    });
    let links = links.as_ref().map_or(&[][..], |links| links);
    fs::read(compile("library", symbol, links)).unwrap()
}

fn library_for(system: &str) -> Vec<u8> {
    let needed = system.ends_with("-gnu").then_some("libc.so.6");
    library(system, "neoc_module_v1", needed)
}

/// A package and the recorded assets of its systems.
struct Folders {
    folder: TempDir,
}

impl Folders {
    fn new(systems: &[&str]) -> Self {
        let folder = TempDir::new().unwrap();
        let folders = Self { folder };
        fs::create_dir(folders.package()).unwrap();
        fs::create_dir(folders.assets()).unwrap();
        let list = systems.iter().map(|system| format!("\"{system}\", "));
        let manifest = format!(
            "-- Mine\nreturn {{ package = {{ name = \"orchard\" }}, native = {{ systems = {{ {} }} }} }}\n",
            list.collect::<String>()
        );
        folders.write("package/loom.config.luau", manifest.as_bytes());
        folders.write("package/init.luau", b"return require(\"@self/native\")\n");
        folders.write("package/native.luau", b"return nil\n");
        folders
    }

    fn package(&self) -> PathBuf {
        self.folder.path().join("package")
    }

    fn assets(&self) -> PathBuf {
        self.folder.path().join("assets")
    }

    fn output(&self) -> PathBuf {
        self.folder.path().join("release")
    }

    fn write(&self, file: &str, content: &[u8]) {
        fs::write(self.folder.path().join(file), content).unwrap();
    }

    /// The asset and the record of this library, as `record` writes them.
    fn add(&self, system: &str, library: &[u8], change: impl FnOnce(&mut Record)) {
        let mut record = Record {
            system: system.to_owned(),
            source: SOURCE.to_owned(),
            sha256: checksum(library),
            types_sha256: checksum(b"return nil\n"),
            needs_v2: false,
            kinds: BTreeSet::new(),
            flags: 0,
            needs: BTreeSet::new(),
            glibc: None,
        };
        change(&mut record);
        self.write(&format!("assets/{}", asset(system)), library);
        let record = serde_json::to_vec(&record).unwrap();
        self.write(&format!("assets/{system}.json"), &record);
    }

    /// Writes the manifest again, with these `needs`.
    fn need(&self, needs: &str) {
        let file = self.package().join("loom.config.luau");
        let manifest = fs::read_to_string(&file).unwrap();
        let start = manifest.split(", needs").next().unwrap();
        let start = start.trim_end_matches(" } }\n");
        fs::write(file, format!("{start}, needs = {needs} }} }}\n")).unwrap();
    }

    fn stage(&self, allow_missing: bool) -> Result<Vec<String>, String> {
        let (package, assets, output) = (self.package(), self.assets(), self.output());
        let staged = stage(&package, &assets, SOURCE, &output, allow_missing)?;
        Ok(staged.missing)
    }

    /// Refuses, names this, and leaves nothing behind.
    fn refuses(&self, expected: &str) {
        for allow_missing in [false, true] {
            let error = self.stage(allow_missing).unwrap_err();
            assert!(error.contains(expected), "{error}");
            let names = fs::read_dir(self.folder.path()).unwrap();
            assert_eq!(names.count(), 2, "something was written");
        }
    }
}

#[test]
fn each_system_of_the_toolchain_is_staged() {
    let systems = systems();
    let names: Vec<_> = systems.iter().map(String::as_str).collect();
    let folders = Folders::new(&names);
    for system in &names {
        folders.add(system, &library_for(system), |_| {});
    }
    assert_eq!(folders.stage(false).unwrap(), Vec::<String>::new());
    let release = folders.output();
    let sums = fs::read_to_string(release.join("SHA256SUMS")).unwrap();
    assert_eq!(sums.lines().count(), systems.len());
    for system in &names {
        let content = fs::read(release.join(asset(system))).unwrap();
        let line = format!("{}  {}", checksum(&content), asset(system));
        assert!(sums.contains(&line), "{sums}");
        assert!(release.join(format!("{system}.json")).exists());
    }
    for file in ["init.luau", "native.luau", "loom.config.luau"] {
        let of_package = fs::read(folders.package().join(file)).unwrap();
        assert_eq!(fs::read(release.join(file)).unwrap(), of_package);
    }
}

#[test]
fn a_system_without_its_files_is_refused_or_left_out() {
    let folders = Folders::new(&[LINUX, "aarch64-apple-darwin"]);
    folders.add(LINUX, &library_for(LINUX), |_| {});
    let error = folders.stage(false).unwrap_err();
    assert!(
        error.starts_with("aarch64-apple-darwin: it has no asset"),
        "{error}"
    );
    assert!(!folders.output().exists());

    assert_eq!(folders.stage(true).unwrap(), ["aarch64-apple-darwin"]);
    let staged = Package::read(&folders.output()).unwrap();
    assert_eq!(staged.systems, BTreeSet::from([LINUX.to_owned()]));
    let manifest = fs::read_to_string(folders.output().join("loom.config.luau")).unwrap();
    assert!(manifest.starts_with("-- Mine\n"), "{manifest}");
}

#[test]
fn half_of_a_system_is_refused() {
    let folders = Folders::new(&[LINUX]);
    folders.add(LINUX, &library_for(LINUX), |_| {});
    let record = folders.assets().join(format!("{LINUX}.json"));
    fs::remove_file(record).unwrap();
    folders.refuses(&format!("{LINUX}: it has no record"));
}

#[test]
fn a_system_that_is_not_advertised_is_refused() {
    let folders = Folders::new(&[LINUX]);
    folders.add(LINUX, &library_for(LINUX), |_| {});
    folders.add(MUSL, b"anything", |_| {});
    folders.refuses(&format!("native-{MUSL}.so: it is for no system"));
    fs::remove_file(folders.assets().join(format!("native-{MUSL}.so"))).unwrap();
    folders.refuses(&format!("{MUSL}.json: it is for no system"));
}

#[test]
fn what_is_not_as_recorded_is_refused() {
    let refused = |change: fn(&mut Record), expected: &str| {
        let folders = Folders::new(&[LINUX]);
        folders.add(LINUX, &library_for(LINUX), change);
        folders.refuses(&format!("{LINUX}: {expected}"));
    };
    refused(|record| record.sha256 = "0".repeat(64), "its checksum");
    refused(|record| record.source = "older".to_owned(), "it is stale");
    refused(
        |record| record.types_sha256 = "0".repeat(64),
        "it was built for other",
    );
    refused(
        |record| record.system = MUSL.to_owned(),
        "its record is for",
    );
    refused(
        |record| record.glibc = Some("2.0".to_owned()),
        "its record says glibc 2.0, and it needs none",
    );
}

#[test]
fn the_manifest_must_list_what_the_libraries_need() {
    let folders = Folders::new(&[LINUX, ARM]);
    folders.add(LINUX, &library_for(LINUX), |record| {
        record.needs = BTreeSet::from(["objects".to_owned()]);
    });
    folders.add(ARM, &library_for(ARM), |record| {
        record.needs = BTreeSet::from(["spawn".to_owned()]);
    });
    let expected = r#"write `needs = {"objects", "spawn"}` in `native`"#;
    folders.refuses(expected);
    for wrong in [r#"{ "objects" }"#, r#"{ "objects", "spawn", "loops" }"#] {
        folders.need(wrong);
        folders.refuses(expected);
    }
    folders.need(r#"{ "spawn", "objects" }"#);
    assert_eq!(folders.stage(false).unwrap(), Vec::<String>::new());
    let release = fs::read_to_string(folders.output().join("loom.config.luau")).unwrap();
    assert!(
        release.contains(r#"needs = { "spawn", "objects" }"#),
        "{release}"
    );
}

#[test]
fn a_library_that_is_left_out_can_need_more() {
    let folders = Folders::new(&[LINUX, ARM]);
    folders.add(LINUX, &library_for(LINUX), |record| {
        record.needs = BTreeSet::from(["objects".to_owned()]);
    });
    folders.need(r#"{ "loops" }"#);
    let error = folders.stage(true).unwrap_err();
    assert!(
        error.contains(r#"`needs = {"loops", "objects"}`"#),
        "{error}"
    );
    folders.need(r#"{ "loops", "objects" }"#);
    assert_eq!(folders.stage(true).unwrap(), [ARM]);
}

#[test]
fn a_manifest_that_the_installer_refuses_is_refused() {
    let list = format!("native = {{ systems = {{ \"{LINUX}\" }} }}");
    let named = format!("native = {{ systems = {{ \"{LINUX}\", more = \"x\" }} }}");
    for (manifest, expected) in [
        (format!("return {{ {list} }}"), "a table `package`"),
        (
            format!("return {{ package = 1, {list} }}"),
            "a table `package`",
        ),
        (
            format!("return {{ package = {{}}, {named} }}"),
            "needs a list `systems`",
        ),
        (
            format!(
                "return {{ package = {{}}, native = {{ systems = {{ \"{LINUX}\" }}, needs = 1 }} }}"
            ),
            "`needs` in `native` is not a list of names",
        ),
    ] {
        let folders = Folders::new(&[LINUX]);
        folders.add(LINUX, &library_for(LINUX), |_| {});
        folders.write("package/loom.config.luau", manifest.as_bytes());
        folders.refuses(expected);
    }
}

#[cfg(unix)]
#[test]
fn text_that_is_not_utf_8_is_an_error() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let mut command = Command::new(env!("CARGO_BIN_EXE_native-release"));
    command.args(["report", ORCHARD]);
    command.arg(OsStr::from_bytes(b"\xff")).arg("results");
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("is not UTF-8"), "{stderr}");
}

#[test]
fn a_library_of_another_system_is_refused() {
    let refused = |system: &str, library: Vec<u8>, expected: &str| {
        let folders = Folders::new(&[system]);
        folders.add(system, &library, |_| {});
        folders.refuses(&format!("{system}: {expected}"));
    };
    let arm = library_for("aarch64-unknown-linux-gnu");
    refused(LINUX, arm, "it is for the processor Aarch64");
    let mac = library_for("x86_64-apple-darwin");
    refused(LINUX, mac.clone(), "it is not a library of this system");
    refused(
        "x86_64-pc-windows-msvc",
        mac,
        "it is not a library of this system",
    );
    refused(
        "aarch64-apple-darwin",
        library_for("x86_64-apple-darwin"),
        "it is for the processor",
    );
    refused(LINUX, b"text".to_vec(), "it is no library");

    let musl = library(LINUX, "neoc_module_v1", Some("libc.so"));
    refused(LINUX, musl, "it needs the C library of `musl`");
    refused(MUSL, library_for(LINUX), "it needs the C library of `gnu`");
    let neither = library(LINUX, "neoc_module_v1", None);
    refused(LINUX, neither, "it does not say which C library");

    for system in [LINUX, "aarch64-apple-darwin", "x86_64-pc-windows-msvc"] {
        let needed = system.ends_with("-gnu").then_some("libc.so.6");
        let other = library(system, "something_else", needed);
        refused(system, other, "it has no symbol `neoc_module_v1`");
    }
}

fn native_release(arguments: &[&str]) -> (bool, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_native-release"));
    let output = command.args(arguments).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        output.status.success(),
        text(output.stdout),
        text(output.stderr),
    )
}

#[test]
fn a_library_that_cargo_built_is_recorded_and_staged() {
    let target = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");

    // As the workflow runs it, but with cargo's profile for development.
    let folder = TempDir::new().unwrap();
    let path = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let (assets, release) = (path("assets"), path("release"));
    let recorded = native_release(&["record", ORCHARD, SOURCE, &assets, "--target-dir", target]);
    assert!(recorded.0, "{recorded:?}");
    let record = fs::read(Path::new(&assets).join(format!("{THIS}.json"))).unwrap();
    let record: Record = serde_json::from_slice(&record).unwrap();
    // `orchard` has objects, a function that may give none, and a loop, whose two methods only the types have.
    assert!(record.needs_v2);
    for kind in [kind::OBJECT_TO_TAKE, kind::OPTIONAL_OBJECT, kind::ANYTHING] {
        assert!(record.kinds.contains(&kind), "{record:?}");
    }
    for name in ["objects", "optional_objects", "loops", "anything"] {
        assert!(record.needs.contains(name), "{record:?}");
    }
    let of_loops = flag::STARTS_LOOP | flag::NEXT;
    assert_eq!(record.flags & of_loops, of_loops, "{record:?}");
    assert_eq!(
        record.glibc.is_some(),
        THIS.ends_with("-linux-gnu"),
        "{record:?}"
    );

    let staged = native_release(&[
        "stage",
        ORCHARD,
        &assets,
        SOURCE,
        &release,
        "--allow-missing",
    ]);
    assert!(staged.0, "{staged:?}");
    assert!(
        staged.1.contains(&format!("{THIS}: needs interface v2")),
        "{staged:?}"
    );
    assert!(
        staged.1.contains("unverified, it has no asset"),
        "{staged:?}"
    );

    let results = path("results");
    fs::create_dir(&results).unwrap();
    let (is_good, table, _) = native_release(&["report", ORCHARD, SOURCE, &results]);
    assert!(is_good);
    assert_eq!(
        table.matches("unverified").count(),
        5 * systems().len(),
        "{table}"
    );
    assert!(!native_release(&["report", ORCHARD, SOURCE, &results, "--require-all"]).0);
}

/// Has cargo build a library with this `source`, whose package has this `name`, and records it.
fn record_source(folders: &Folders, name: &str, source: &str) -> Record {
    let target = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");
    let module = concat!(env!("CARGO_MANIFEST_DIR"), "/../neoc-module");
    let manifest = format!(
        "[package]\nname = \"{name}\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n\
         [dependencies]\nneoc-module = {{ path = '{module}' }}\n[workspace]\n"
    );
    folders.write("package/Cargo.toml", manifest.as_bytes());
    fs::create_dir(folders.package().join("src")).unwrap();
    folders.write("package/src/lib.rs", source.as_bytes());
    // `record` builds only with a lock file.
    let mut cargo = Command::new("cargo");
    cargo.args(["generate-lockfile", "--offline"]);
    let locked = cargo.current_dir(folders.package()).output().unwrap();
    assert!(locked.status.success(), "{locked:?}");

    let arguments = ["--target-dir", target];
    record(&folders.package(), SOURCE, &folders.assets(), &arguments).unwrap()
}

/// As [`record_source`], for a library with only the function `f`.
fn record_function(folders: &Folders, name: &str, function: &str) -> Record {
    let source = format!(
        "neoc_module::export!(|| neoc_module::Module::new().function(\"f\", {function}));\n"
    );
    record_source(folders, name, &source)
}

/// Both of these `needs` are refused with one of the two left out, and staged with both.
fn needs_all_of(folders: &Folders, record: &Record, needs: &[&str]) {
    let names = needs.iter().map(|name| (*name).to_owned());
    assert_eq!(record.needs, names.collect::<BTreeSet<_>>(), "{record:?}");
    let list = |needs: &[&str]| {
        let quoted: Vec<_> = needs.iter().map(|name| format!("\"{name}\"")).collect();
        format!("{{{}}}", quoted.join(", "))
    };
    let expected = format!("write `needs = {}` in `native`", list(needs));
    for left_out in needs {
        let wrong: Vec<_> = needs
            .iter()
            .filter(|name| *name != left_out)
            .copied()
            .collect();
        folders.need(&list(&wrong));
        folders.refuses(&expected);
    }
    folders.need(&list(needs));
    assert_eq!(folders.stage(false).unwrap(), Vec::<String>::new());
}

/// Without a type of objects, so only the kind says that the first interface does not do.
#[test]
fn a_library_that_takes_any_value_needs_the_second_interface() {
    let folders = Folders::new(&[THIS]);
    let record = record_function(&folders, "anything", "|_: neoc_module::Anything| {}");
    assert!(record.needs_v2, "{record:?}");
    assert_eq!(record.needs, BTreeSet::from(["anything".to_owned()]));
}

/// `orchard` has each kind of its listed results elsewhere too, so this library has kinds that only a listed result has.
#[test]
fn the_kinds_of_listed_results_are_recorded() {
    let folders = Folders::new(&[THIS]);
    let function = "|| (1_u32, Some(2_u64), 3_u32, true)";
    let record = record_function(&folders, "listed", function);
    assert!(!record.needs_v2, "{record:?}");
    for kind in [kind::U32, kind::BOOL, kind::OPTIONAL_U64] {
        assert!(record.kinds.contains(&kind), "{record:?}");
    }
    needs_all_of(&folders, &record, &["listed_results", "optional_integers"]);
}

#[test]
fn objects_among_several_results_are_recorded() {
    let source = |result: &str| {
        format!(
            "use neoc_module::{{Module, Object, ScriptObject}};\n\
             struct End;\n\
             impl ScriptObject for End {{ const NAME: &'static str = \"End\"; }}\n\
             neoc_module::export!(|| Module::new().function(\"f\", || {result}));\n"
        )
    };
    let folders = Folders::new(&[THIS]);
    let record = record_source(&folders, "paired", &source("(Object::new(End), true)"));
    assert!(record.needs_v2, "{record:?}");
    needs_all_of(&folders, &record, &["objects", "objects_in_results"]);
    let folders = Folders::new(&[THIS]);
    let result = "(1_u32, true, 3_u32, Object::new(End))";
    let record = record_source(&folders, "four", &source(result));
    let needs = ["listed_results", "objects", "objects_in_results"];
    needs_all_of(&folders, &record, &needs);
}

#[test]
fn a_report_says_what_was_tried_where() {
    let folder = TempDir::new().unwrap();
    let systems = BTreeSet::from([LINUX.to_owned(), MUSL.to_owned()]);
    let write = |name: &str, results: &Results| {
        let results = serde_json::to_vec(results).unwrap();
        fs::write(folder.path().join(name), results).unwrap();
    };
    let of = |source, require_all| report(&systems, source, folder.path(), require_all);
    let report = |require_all| of(SOURCE, require_all).unwrap();
    let results = |compile, install| Results {
        system: LINUX.to_owned(),
        source: SOURCE.to_owned(),
        compile,
        link: compile,
        install,
        check: install,
        run: install,
    };
    write("build.json", &results(Outcome::Passed, Outcome::NotRun));
    write("install.json", &results(Outcome::NotRun, Outcome::Passed));
    let (table, is_good) = report(false);
    assert!(is_good);
    let line = format!("| {LINUX} | passed | passed | passed | passed | passed |");
    assert!(table.contains(&line), "{table}");
    let line =
        format!("| {MUSL} | unverified | unverified | unverified | unverified | unverified |");
    assert!(table.contains(&line), "{table}");
    assert!(!report(true).1);

    // The worse of two results counts.
    write("again.json", &results(Outcome::NotRun, Outcome::Failed));
    let (table, is_good) = report(false);
    assert!(!is_good);
    let line = format!("| {LINUX} | passed | passed | failed | failed | failed |");
    assert!(table.contains(&line), "{table}");

    let error = of("older", false).unwrap_err();
    assert!(
        error.contains("it is of source `0123abc`, not `older`"),
        "{error}"
    );
}

#[test]
fn the_workflow_has_each_system_of_the_toolchain() {
    let workflow = include_str!("../../../.github/workflows/native-packages.yml");
    for job in ["build", "install"] {
        let (_, after) = workflow.split_once(&format!("\n  {job}:\n")).unwrap();
        let (matrix, _) = after.split_once("\n    steps:\n").unwrap();
        let listed = matrix
            .lines()
            .filter_map(|line| line.trim().strip_prefix("- system: "));
        let listed: BTreeSet<_> = listed.map(str::to_owned).collect();
        assert_eq!(listed, systems(), "the job `{job}`");
    }
}
