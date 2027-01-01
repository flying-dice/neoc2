//! When `neoc package publish` sends nothing to anybody. What it does for a release is tested in `src/package/on_github.rs`, because
//! the program itself only takes github.com for that. Nothing leaves this computer.
//!
//! A file of its own: on Linux, a program cannot start while a test beside this one has just inherited the open copy of it.
#![cfg(unix)]

#[allow(dead_code, reason = "other tests use all of it")]
mod packages;

use std::{fs, os::unix::fs::PermissionsExt, process::Output};

use tempfile::TempDir;

use packages::{github::GitHub, program};

const MANIFEST: &str = "return { package = { name = \"pears\", version = \"1.2.0\" } }\n";

#[test]
fn nothing_is_sent_without_a_new_version_for_github() {
    packages::build_programs(&["neoc-cli"]);
    let root = TempDir::new().unwrap();
    let [programs, package] = ["programs", "pears"].map(|name| root.path().join(name));
    for folder in [&programs, &package] {
        fs::create_dir(folder).unwrap();
    }
    fs::write(package.join("init.luau"), "return 3\n").unwrap();
    fs::write(package.join("loom.config.luau"), MANIFEST).unwrap();
    let gh = programs.join("gh");
    fs::write(&gh, "#!/bin/sh\n: > asked\n").unwrap();
    fs::set_permissions(&gh, PermissionsExt::from_mode(0o755)).unwrap();
    let mirror = GitHub::start();
    let publish = |options: &[&str]| -> Output {
        let arguments = ["package", "publish", "--output", "out", "pears"];
        let mut neoc = program("neoc", root.path(), &arguments);
        neoc.args(options).env("PATH", &programs);
        neoc.env("NEOC_GITHUB_URL", &mirror.url).output().unwrap()
    };

    let output = publish(&[]);
    assert!(output.status.success(), "{output:?}");
    assert!(root.path().join("out/pears-1.2.0/pears.tar.gz").is_file());

    // The version is there now, which is found out before the tag is looked for.
    let output = publish(&["--github", "example/pears"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stderr.contains("is there already"), "{stderr}");

    assert!(!root.path().join("asked").exists(), "it has started `gh`");
    assert!(!mirror.was_asked_for(""), "it has asked the mirror");
}
