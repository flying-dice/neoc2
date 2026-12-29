//! Folders as only Windows has them: on a network share, with a junction, or with a name that is not Unicode.
//!
//! The test of a share is left out unless asked for: `cargo test -p neoc-install --test windows_folders -- --include-ignored`

#![cfg(windows)]

use std::{
    ffi::OsString,
    fs,
    os::windows::ffi::OsStringExt,
    path::Path,
    process::{Command, Output},
};

/// Runs `neoc-install` in the project.
fn install(project: &Path, package: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_neoc-install"));
    command.args(package).current_dir(project);
    command.output().unwrap()
}

/// What it printed, once it has succeeded.
fn installed(project: &Path, package: Option<&str>) -> String {
    let output = install(project, package);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn write(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

/// The path of a folder on a drive as this computer shares it for its administrators: how it is typed, and how neoc writes it.
fn on_share(folder: &Path) -> (String, String) {
    let (drive, rest) = folder.to_str().unwrap().split_once(r":\").unwrap();
    let typed = format!(r"\\localhost\{drive}$\{rest}");
    let written = format!("file:////localhost/{drive}$/{}", rest.replace('\\', "/"));
    (typed, written)
}

/// The `init.luau` of the only installed package with this name.
fn entry_of(project: &Path, name: &str) -> String {
    let packages = project.join("neoc_packages/other").join(name);
    let package = fs::read_dir(packages).unwrap().next().unwrap().unwrap();
    fs::read_to_string(package.path().join(name).join("init.luau")).unwrap()
}

fn assert_contains(file: &Path, part: &str) {
    let text = fs::read_to_string(file).unwrap();
    assert!(text.contains(part), "{part}: {text}");
}

#[test]
#[ignore = "not every Windows account can reach the share of its drive"]
fn a_folder_on_a_share_is_installed_with_what_it_uses_there() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let pears = root.path().join("libs").join("pears");
    let plums = root.path().join("libs").join("plums");
    write(&pears.join("init.luau"), "return 3");
    write(
        &pears.join("loom.config.luau"),
        r#"return { package = { name = "pears", dependencies = { plums = "file:../plums" } } }"#,
    );
    write(&plums.join("init.luau"), "return 5");
    let (typed, pears) = on_share(&pears);
    let (_, plums) = on_share(&plums);

    installed(&project, Some(&typed));
    assert_contains(&project.join("loom.config.luau"), &pears);
    assert_contains(&project.join("neoc.lock"), &pears);
    assert_contains(&project.join("neoc.lock"), &plums);
    assert_eq!(entry_of(&project, "pears"), "return 3");
    assert_eq!(entry_of(&project, "plums"), "return 5");
    assert_eq!(
        installed(&project, None).trim_end(),
        "everything is installed"
    );
}

#[test]
fn a_name_that_is_not_unicode_is_refused() {
    let project = tempfile::tempdir().unwrap();
    let pears = project.path().join("pears");
    write(&pears.join("init.luau"), "return 3");
    // Half of a pair of UTF-16.
    let mut name = OsString::from_wide(&[0xd800]);
    name.push(".luau");
    fs::write(pears.join(name), "return 1").unwrap();

    let output = install(project.path(), Some("./pears"));
    assert!(!output.status.success(), "{output:?}");
    let error = String::from_utf8(output.stderr).unwrap();
    let expected = "it has a file with a name that is not in Unicode, `\u{fffd}.luau`";
    assert!(error.contains(expected), "{error}");
    assert!(!project.path().join("neoc.lock").exists());
}

#[test]
fn a_junction_is_left_out_and_named() {
    let project = tempfile::tempdir().unwrap();
    let pears = project.path().join("pears");
    let elsewhere = project.path().join("elsewhere");
    write(&pears.join("init.luau"), "return 3");
    write(&elsewhere.join("a.luau"), "return 1");
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(pears.join("linked"))
        .arg(&elsewhere)
        .status();
    assert!(made.unwrap().success());

    let output = installed(project.path(), Some("./pears"));
    let expected = "warning: neoc left out what is no file or folder in `file:pears`, such as a link: `linked`";
    assert!(output.contains(expected), "{output}");
    assert_eq!(entry_of(project.path(), "pears"), "return 3");
}
