//! Paths of scripts that not every system has, so they are not in the features.

use std::{fs, path::Path, process::Command};

use tempfile::TempDir;

/// Runs `neoc` in the folder. Returns what it prints, and its error.
fn run(folder: &Path, script: &Path) -> (String, String) {
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    let output = neoc.arg(script).current_dir(folder).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (text(output.stdout), text(output.stderr))
}

/// The system follows the link before the `..`, so the script is not where its path seems to lead.
#[cfg(unix)]
#[test]
fn a_script_behind_a_link_loads_the_files_next_to_it() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir_all(dir.join("real/sub")).unwrap();
    symlink(dir.join("real/sub"), dir.join("link")).unwrap();
    fs::write(
        dir.join("real/main.luau"),
        "print(require('./pears')) error('sold out')",
    )
    .unwrap();
    fs::write(dir.join("real/pears.luau"), "return 'mine'").unwrap();
    fs::write(dir.join("pears.luau"), "return 'of another folder'").unwrap();

    let full = dir.join("link/../main.luau");
    for script in [
        "real/main.luau",
        "link/../main.luau",
        "real/sub/../main.luau",
    ] {
        let (stdout, stderr) = run(dir, Path::new(script));
        assert_eq!(stdout, "mine\n", "{script}: {stderr}");
        assert!(stderr.starts_with("real/main.luau:1: sold out"), "{stderr}");
    }
    assert_eq!(run(dir, &full).0, "mine\n");
    assert_eq!(
        run(&dir.join("real/sub"), Path::new("../main.luau")).0,
        "mine\n"
    );
}

/// Only the `..` changes where a path leads, not a link after it.
#[cfg(unix)]
#[test]
fn dots_before_a_link_do_not_change_what_a_script_loads() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir_all(dir.join("far/shop")).unwrap();
    fs::create_dir(dir.join("fruit")).unwrap();
    symlink(dir.join("far/shop"), dir.join("shop")).unwrap();
    fs::write(dir.join("far/shop/main.luau"), "print(require('../pears'))").unwrap();
    fs::write(dir.join("far/pears.luau"), "return 'far'").unwrap();
    fs::write(dir.join("pears.luau"), "return 'near'").unwrap();

    for script in ["shop/main.luau", "fruit/../shop/main.luau"] {
        let (stdout, stderr) = run(dir, Path::new(script));
        assert_eq!(stdout, "near\n", "{script}: {stderr}");
    }
}

/// `C:main.luau` is in the current directory of drive `C:`.
#[cfg(windows)]
#[test]
fn a_script_in_the_current_directory_of_a_drive_loads_the_files_next_to_it() {
    use std::path::{Component, Prefix};

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::write(dir.join("main.luau"), "print(require('./pears'))").unwrap();
    fs::write(dir.join("pears.luau"), "return 3").unwrap();

    let Some(Component::Prefix(prefix)) = dir.components().next() else {
        panic!("{} has no drive", dir.display());
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        println!("not tested: the folder for temporary files is on no drive");
        return;
    };
    let script = format!("{}:main.luau", char::from(letter));
    let (stdout, stderr) = run(dir, Path::new(&script));
    assert_eq!(stdout.trim_end(), "3", "{stderr}");
}

/// On Linux, because macOS refuses to make a folder with such a name.
#[cfg(target_os = "linux")]
#[test]
fn a_script_in_a_folder_that_is_not_utf_8_loads_no_file_of_another_folder() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let dir = TempDir::new().unwrap();
    let folder = dir.path().join(OsStr::from_bytes(b"\xff"));
    let alike = dir.path().join("\u{fffd}");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&alike).unwrap();
    fs::write(folder.join("main.luau"), r#"require("./pears")"#).unwrap();
    fs::write(alike.join("pears.luau"), "return 3").unwrap();

    let (_, error) = run(dir.path(), &folder.join("main.luau"));
    assert!(error.contains("require is not supported"), "{error}");
}
