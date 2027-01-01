//! `neoc package publish --github` with a GitHub of its own, and a `gh` that only notes what it is asked. Nothing leaves this computer.
//!
//! A file of its own: on Linux, a program cannot start while a test beside this one has just inherited the open copy of it.
#![cfg(unix)]

#[allow(dead_code, reason = "other tests use all of it")]
mod packages;

use std::{fs, os::unix::fs::PermissionsExt, process::Output};

use tempfile::TempDir;

use packages::{github::GitHub, program};

const REPOSITORY: &str = "example/pears";
const FILES: [(&str, &str); 2] = [
    ("init.luau", "return 3\n"),
    (
        "loom.config.luau",
        "return { package = { name = \"pears\", version = \"1.2.0-rc.1\" } }\n",
    ),
];
/// A file `fails` beside it makes it fail.
const GH: &str = "#!/bin/sh\nprintf '%s\\n' \"$@\" > asked\n[ ! -e fails ]\n";

#[test]
fn a_release_has_the_files_that_were_checked() {
    packages::build_programs(&["neoc-cli"]);
    let root = TempDir::new().unwrap();
    let [programs, package] = ["programs", "pears"].map(|name| root.path().join(name));
    for folder in [&programs, &package] {
        fs::create_dir(folder).unwrap();
    }
    for (path, text) in FILES {
        fs::write(package.join(path), text).unwrap();
    }
    let github = GitHub::start();
    let run = || -> Output {
        let publish = ["package", "publish", "--output", "out"];
        let mut neoc = program("neoc", root.path(), &publish);
        neoc.args(["--github", REPOSITORY, "pears"]);
        // Only this `gh` can be found, never the one of the user.
        neoc.env("PATH", &programs);
        neoc.env("NEOC_GITHUB_URL", &github.url).output().unwrap()
    };
    let fails = |reason: &str| {
        let output = run();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(stderr.contains(reason), "{stderr}");
    };
    let release = |files: &[(&str, &str)]| {
        let files = files.iter();
        let files = files.map(|(path, text)| ((*path).to_owned(), (*text).to_owned()));
        github.release(REPOSITORY, "v1.2.0-rc.1", &files.collect::<Vec<_>>());
    };
    let out = root.path().join("out");

    fails("with a tag `v1.2.0-rc.1`");
    release(&[("init.luau", "return 4\n"), FILES[1]]);
    fails("does not have the same files as the package: `init.luau`");
    assert!(!out.exists(), "it has published what is not in the tag");

    release(&FILES);
    fails("`gh`, the command line of GitHub, does not start");
    fs::remove_dir_all(&out).unwrap();

    let gh = programs.join("gh");
    fs::write(&gh, GH).unwrap();
    fs::set_permissions(&gh, PermissionsExt::from_mode(0o755)).unwrap();
    fs::write(root.path().join("fails"), "").unwrap();
    fails("`gh` made no release");
    fs::remove_dir_all(&out).unwrap();
    fs::remove_file(root.path().join("fails")).unwrap();

    let output = run();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let released = "released example/pears@v1.2.0-rc.1 on GitHub";
    assert!(stdout.contains(released), "{stdout}");
    let asked = fs::read_to_string(root.path().join("asked")).unwrap();
    assert_eq!(
        asked.lines().collect::<Vec<_>>(),
        [
            "release",
            "create",
            "v1.2.0-rc.1",
            "out/pears-1.2.0-rc.1/pears.tar.gz",
            "out/pears-1.2.0-rc.1/SHA256SUMS",
            "--repo",
            "example/pears",
            "--verify-tag",
            "--title",
            "v1.2.0-rc.1",
            "--notes",
            "Install with `neoc install example/pears@v1.2.0-rc.1`",
            "--prerelease",
        ]
    );
}
