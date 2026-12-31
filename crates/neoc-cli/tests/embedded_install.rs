//! `neoc` installs packages by itself, without another program beside it.

use std::{
    env::consts::EXE_SUFFIX,
    fs,
    path::Path,
    process::{Command, Output},
};

use neoc_packages::installer;
use tempfile::TempDir;

fn run(neoc: &Path, project: &Path, arguments: &[&str]) -> Output {
    let mut neoc = Command::new(neoc);
    neoc.args(arguments).current_dir(project);
    neoc.output().unwrap()
}

/// What it printed, once it has succeeded without a warning.
fn printed(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// All in one test: on Linux, a program cannot start while a test beside this one has just inherited the open copy of it.
#[test]
fn neoc_alone_in_a_folder_installs_packages() {
    let root = TempDir::new().unwrap();
    let [bin, project, package] = ["bin", "project", "rust"].map(|name| root.path().join(name));
    for folder in [&bin, &project, &package] {
        fs::create_dir(folder).unwrap();
    }
    let neoc = bin.join(format!("neoc{EXE_SUFFIX}"));
    fs::copy(env!("CARGO_BIN_EXE_neoc"), &neoc).unwrap();
    let manifest = "return { package = { name = \"app\" } }\n";
    fs::write(project.join("loom.config.luau"), manifest).unwrap();
    fs::write(project.join("main.luau"), "print(require('@rust'))").unwrap();
    fs::write(package.join("init.luau"), "return 'installed'").unwrap();

    let help = printed(run(&neoc, &project, &["install", "--help"]));
    assert!(help.contains("usage: neoc install"), "{help}");

    // Only a host can say what it has, and only to the program `neoc-install`.
    for option in [installer::RESERVED_ALIASES, installer::NATIVE_CAPABILITIES] {
        let output = run(&neoc, &project, &["install", option, "", "../rust"]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        let expected = format!("there is no option `{option}`\nusage: neoc install");
        assert!(error.starts_with(&expected), "{error}");
        assert!(!project.join("neoc.lock").exists());
    }

    // `neoc` has no `@rust` of its own, so a package can have that name.
    printed(run(&neoc, &project, &["install", "../rust"]));
    assert_eq!(printed(run(&neoc, &project, &["main.luau"])), "installed\n");
    printed(run(&neoc, &project, &["install", "--locked"]));
}
