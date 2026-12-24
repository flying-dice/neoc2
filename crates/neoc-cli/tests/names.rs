//! Paths whose meaning depends on the system, the disk or the home folder. The features only have paths that are
//! the same everywhere.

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

/// The folder in front of the `..` is no link, so the link before it stays.
#[cfg(unix)]
#[test]
fn dots_after_a_folder_behind_a_link_stay_behind_the_link() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir_all(dir.join("far/shop/sub")).unwrap();
    symlink(dir.join("far/shop"), dir.join("shop")).unwrap();
    fs::write(dir.join("far/shop/main.luau"), "print(require('../pears'))").unwrap();
    fs::write(dir.join("far/pears.luau"), "return 'far'").unwrap();
    fs::write(dir.join("pears.luau"), "return 'near'").unwrap();

    let (stdout, stderr) = run(dir, Path::new("shop/sub/../main.luau"));
    assert_eq!(stdout, "near\n", "{stderr}");
}

#[cfg(unix)]
#[test]
fn a_link_is_one_module_in_upper_and_lower_case() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::write(dir.join("fruit.luau"), "return {}").unwrap();
    symlink(dir.join("fruit.luau"), dir.join("pears.luau")).unwrap();
    let main = "local found, same = pcall(require, './PEARS')
        print(if found then same == require('./pears') else 'not found')";
    fs::write(dir.join("main.luau"), main).unwrap();

    let is_one_file = dir.join("PEARS.luau").exists();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    let expected = if is_one_file { "true\n" } else { "not found\n" };
    assert_eq!(stdout, expected, "{stderr}");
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

#[test]
fn an_alias_can_be_in_the_home_folder_or_name_a_whole_file() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("shared")).unwrap();
    fs::write(dir.join("shared/pears.luau"), "return 3").unwrap();
    let aliases = serde_json::json!({ "aliases": {
        "home": "~/shared",
        "file": dir.join("shared/pears.luau"),
    } });
    fs::write(dir.join(".luaurc"), aliases.to_string()).unwrap();
    fs::write(
        dir.join("main.luau"),
        "print(require('@home/pears'), require('@file'))",
    )
    .unwrap();

    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau").current_dir(dir);
    let output = neoc
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        "3\t3",
        "{output:?}"
    );
}

/// `~` is the home folder in an alias, but not here.
#[test]
fn a_folder_can_have_the_name_of_the_home_folder() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("~")).unwrap();
    fs::write(dir.join("~/main.luau"), "print(require('./pears'))").unwrap();
    fs::write(dir.join("~/pears.luau"), "return 3").unwrap();
    let (stdout, stderr) = run(dir, Path::new("~/main.luau"));
    assert_eq!(stdout.trim_end(), "3", "{stderr}");
}

/// On Windows and most Macs both names are one file.
#[test]
fn a_file_is_one_module_in_upper_and_lower_case() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("fruit")).unwrap();
    // A small sigma has a second form for the end of a word.
    fs::write(dir.join("fruit/a\u{3c3}.luau"), "return {}").unwrap();
    let main = "local pears = require('./fruit/a\u{3c3}')
        for _, name in { './FRUIT/A\u{3a3}', './Fruit/a\u{3c3}' } do
            local found, same = pcall(require, name)
            print(if found then same == pears else 'not found')
        end";
    fs::write(dir.join("main.luau"), main).unwrap();

    let is_one_file = dir.join("FRUIT/A\u{3a3}.luau").exists();
    let expected = if is_one_file { "true" } else { "not found" };
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines, [expected; 2], "{stderr}");
}

/// Windows has more ways to write a path. All of these lead to the same folder.
#[cfg(windows)]
#[test]
fn a_script_loads_its_files_however_windows_writes_the_path() {
    use std::path::{Component, Prefix};

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    let main = r"local red = require('@red')
        print(red == require('./fruit/red') and red == require('./FRUIT/Red') and red == require('@full'))";
    let full = dir.join("fruit/red").to_str().unwrap().replace('\\', "/");
    let aliases = serde_json::json!({ "aliases": { "red": r".\fruit\red", "full": full } });
    let aliases = aliases.to_string();
    fs::create_dir(dir.join("fruit")).unwrap();
    fs::write(dir.join("main.luau"), main).unwrap();
    fs::write(dir.join("fruit/red.luau"), "return {}").unwrap();
    fs::write(dir.join(".luaurc"), aliases).unwrap();

    let whole = dir.join("main.luau").to_str().unwrap().to_owned();
    let mut scripts = vec![whole.clone(), whole.to_uppercase(), r".\main.luau".into()];
    if let Some(Component::Prefix(prefix)) = dir.components().next()
        && let Prefix::Disk(letter) = prefix.kind()
    {
        // In the current directory of the drive, and on the current drive.
        scripts.push(format!("{}:main.luau", char::from(letter)));
        scripts.push(whole[2..].to_owned());
    }
    for script in scripts {
        let (stdout, stderr) = run(dir, Path::new(&script));
        assert_eq!(stdout.trim_end(), "true", "{script}: {stderr}");
    }
}

/// On Linux, because macOS refuses to make a folder with such a name.
#[cfg(target_os = "linux")]
#[test]
fn a_script_in_a_folder_that_is_not_utf_8_loads_the_files_next_to_it() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let dir = TempDir::new().unwrap();
    let folder = dir.path().join(OsStr::from_bytes(b"\xff"));
    let alike = dir.path().join("\u{fffd}");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&alike).unwrap();
    fs::write(folder.join("main.luau"), "print(require('./pears'))").unwrap();
    fs::write(folder.join("pears.luau"), "return 'mine'").unwrap();
    fs::write(alike.join("pears.luau"), "return 'of another folder'").unwrap();

    for (folder, script) in [
        (dir.path(), folder.join("main.luau")),
        (&folder, "main.luau".into()),
    ] {
        let (stdout, stderr) = run(folder, &script);
        assert_eq!(stdout, "mine\n", "{stderr}");
    }
}
