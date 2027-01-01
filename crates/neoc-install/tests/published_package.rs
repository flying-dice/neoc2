//! Builds and publishes a package with a native module by `neoc package`, and installs it into a clean project after its source is gone.

#[allow(dead_code, reason = "other tests use all of it")]
mod packages;

use std::{
    env::consts::DLL_SUFFIX,
    fs,
    path::Path,
    process::{Command, Output},
};

use native_release::{THIS, asset};
use tempfile::TempDir;

use packages::{files_in, locked_copy, program, project};

const MODULE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../neoc-module");
/// Apart from the other programs, since `neoc package build` always makes a release build.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/published-package");
const ARCHIVE: &str = "../releases/pears-1.2.0/pears.tar.gz";

/// Whoever loads it leaves a file where this variable leads, so the test sees whether a command did more than read it.
const LIBRARY: &str = r#"
fn module() -> neoc_module::Module {
    if let Some(path) = std::env::var_os("PEARS_LOADED") {
        std::fs::write(path, "").unwrap();
    }
    neoc_module::Module::new().function("count", || 3_u32)
}

neoc_module::export!(module);
"#;

fn manifest(systems: &[&str]) -> String {
    format!(
        "return {{ package = {{ name = \"pears\", version = \"1.2.0\" }}, native = {{ systems = {{ \"{}\" }} }} }}\n",
        systems.join("\", \"")
    )
}

fn write_package(folder: &Path) {
    let cargo = format!(
        "[package]\nname = \"pears\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n\
         [dependencies]\nneoc-module = {{ path = '{MODULE}' }}\n[workspace]\n"
    );
    fs::create_dir_all(folder.join("src")).unwrap();
    for (path, text) in [
        ("Cargo.toml", cargo.as_str()),
        ("src/lib.rs", LIBRARY),
        ("init.luau", "return require(\"@self/native\")\n"),
        (
            "native.luau",
            "return (nil :: any) :: { count: () -> number }\n",
        ),
        ("loom.config.luau", manifest(&[THIS]).as_str()),
    ] {
        fs::write(folder.join(path), text).unwrap();
    }
    // A build needs the lock file, as for any package that is released.
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args(["generate-lockfile", "--offline"]);
    let output = cargo.current_dir(folder).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn succeeds(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn fails(output: &Output, reason: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stderr.contains(reason), "{stderr}");
}

#[test]
fn a_native_package_is_built_published_and_installed_without_its_source() {
    packages::build_programs(&["neoc-cli"]);
    let root = TempDir::new().unwrap();
    let package = root.path().join("pears");
    write_package(&package);
    let loaded = root.path().join("loaded");
    let neoc = |folder: &Path, arguments: &[&str]| {
        let mut command = program("neoc", folder, arguments);
        command.env("PEARS_LOADED", &loaded).output().unwrap()
    };
    let publish = ["package", "publish", "--output", "../releases"];

    let build = ["package", "build", "--", "--target-dir", TARGET];
    let mut without_cargo = program("neoc", &package, &build);
    without_cargo.env("CARGO", root.path().join("no-cargo"));
    fails(&without_cargo.output().unwrap(), "cargo does not start");
    let stdout = succeeds(&neoc(&package, &build));
    assert!(
        stdout.contains(&format!("{THIS}: the native module fits")),
        "{stdout}"
    );
    assert!(loaded.exists(), "only the library says what it needs");

    // From here on, nothing but the script may load it.
    fs::remove_file(&loaded).unwrap();
    let stdout = succeeds(&neoc(&package, &["package", "check"]));
    assert!(
        stdout.contains(&format!("{THIS}: the native module fits")),
        "{stdout}"
    );
    assert!(!stdout.contains("target/"), "{stdout}");

    refuses_what_does_not_fit(&package, &neoc, &publish);
    assert!(!root.path().join("releases").exists());

    succeeds(&neoc(&package, &publish));
    let release = root.path().join("releases/pears-1.2.0");
    for file in ["pears.tar.gz", "SHA256SUMS", &asset(THIS)] {
        assert!(release.join(file).is_file(), "{file}");
    }
    fs::remove_dir_all(&package).unwrap();

    let shop = root.path().join("shop");
    fs::create_dir(&shop).unwrap();
    fs::copy(
        project().path().join("loom.config.luau"),
        shop.join("loom.config.luau"),
    )
    .unwrap();
    let stdout = succeeds(&neoc(&shop, &["install", ARCHIVE]));
    assert!(stdout.contains(", with native code"), "{stdout}");
    assert!(!loaded.exists(), "a command has loaded the library");

    fs::write(shop.join("main.luau"), "print(require('@pears').count())\n").unwrap();
    let denied = neoc(&shop, &["--no-prompt", "main.luau"]);
    fails(&denied, "permission denied for module `pears`");
    assert!(!loaded.exists(), "it was loaded without a permission");
    let run = ["--allow", "pears", "main.luau"];
    assert_eq!(succeeds(&neoc(&shop, &run)).trim_end(), "3");

    another_library_is_refused(root.path(), &shop, &release, &neoc);
}

/// Each mistake is named, and nothing is published.
fn refuses_what_does_not_fit(
    package: &Path,
    neoc: &impl Fn(&Path, &[&str]) -> Output,
    publish: &[&str],
) {
    let assets = package.join("target/neoc-package");
    let with_other = |file: &Path, content: &[u8], reason: &str| {
        let before = fs::read(file).unwrap();
        fs::write(file, content).unwrap();
        fails(&neoc(package, publish), reason);
        fs::write(file, before).unwrap();
    };
    let library = assets.join(asset(THIS));
    with_other(&library, b"text", "its checksum is not that of its record");
    let source = package.join("src/lib.rs");
    with_other(&source, b"// changed", "it is stale");
    let other = "z80-sharp-mz700";
    with_other(
        &package.join("loom.config.luau"),
        manifest(&[THIS, other]).as_bytes(),
        &format!("{other}: it has no asset"),
    );

    // A file that is as recorded, but no library of this system.
    let record = assets.join(format!("{THIS}.json"));
    let text = fs::read_to_string(&record).unwrap();
    let mut changed: serde_json::Value = serde_json::from_str(&text).unwrap();
    // `printf text | sha256sum`
    changed["sha256"] = "982d9e3eb996f559e633f4d194def3761d909f5a3b647d1a851fead67c32c9d1".into();
    let before = fs::read(&library).unwrap();
    fs::write(&library, "text").unwrap();
    let changed = changed.to_string();
    with_other(&record, changed.as_bytes(), "it is no library");
    fs::write(&library, before).unwrap();
}

/// As for a release on GitHub, `neoc.lock` has the checksum of each library.
fn another_library_is_refused(
    root: &Path,
    shop: &Path,
    release: &Path,
    neoc: &impl Fn(&Path, &[&str]) -> Output,
) {
    let library = release.join(asset(THIS));
    let content = fs::read(&library).unwrap();
    fs::write(&library, [&content[..], b"changed"].concat()).unwrap();
    // Beside the project, so that its path to the archive leads there too.
    let copy = locked_copy(shop);
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    for (path, content) in files_in(copy.path()) {
        fs::write(other.join(path.file_name().unwrap()), content).unwrap();
    }
    let before = files_in(&other);
    fails(&neoc(&other, &["install"]), "is not what it should be");
    assert_eq!(files_in(&other), before);

    fs::write(&library, content).unwrap();
    succeeds(&neoc(&other, &["install", "--locked"]));
    let installed = files_in(&other);
    let name = format!("native{DLL_SUFFIX}");
    assert!(installed.keys().any(|path| path.ends_with(&name)));
}
