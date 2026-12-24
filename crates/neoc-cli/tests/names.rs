//! Paths whose meaning depends on the system, the disk or the home folder. The features only have paths that are
//! the same everywhere.

use std::{fs, path::Path, process::Command};

use tempfile::TempDir;

/// Runs `neoc` in the folder. Returns what it prints, and its error.
fn run(folder: &Path, script: &Path) -> (String, String) {
    run_with(folder, script, &[])
}

/// The same with these environment variables.
fn run_with(folder: &Path, script: &Path, variables: &[(&str, &Path)]) -> (String, String) {
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg(script).current_dir(folder);
    neoc.envs(variables.iter().copied());
    let output = neoc.output().unwrap();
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

#[cfg(unix)]
#[test]
fn a_file_behind_a_link_is_one_module() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("fruit")).unwrap();
    fs::write(dir.join("fruit/pears.luau"), "return {}").unwrap();
    symlink(dir.join("fruit"), dir.join("shop")).unwrap();
    symlink(dir.join("fruit/pears.luau"), dir.join("apples.luau")).unwrap();
    let main = "local pears = require('./fruit/pears')
        print(pears == require('./shop/pears') and pears == require('./apples'))";
    fs::write(dir.join("main.luau"), main).unwrap();

    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    assert_eq!(stdout, "true\n", "{stderr}");
}

/// Only a `..` after a link leads out of the folder behind it. Everywhere else the link stays.
#[cfg(unix)]
#[test]
fn a_link_stays_in_the_path_of_a_script() {
    use std::os::unix::fs::symlink;

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir_all(dir.join("far/shop/sub")).unwrap();
    fs::create_dir(dir.join("fruit")).unwrap();
    symlink(dir.join("far/shop"), dir.join("shop")).unwrap();
    fs::write(dir.join("far/shop/main.luau"), "print(require('../pears'))").unwrap();
    fs::write(dir.join("far/pears.luau"), "return 'far'").unwrap();
    fs::write(dir.join("pears.luau"), "return 'near'").unwrap();

    for script in [
        "shop/main.luau",
        "fruit/../shop/main.luau",
        "shop/sub/../main.luau",
    ] {
        let (stdout, stderr) = run(dir, Path::new(script));
        assert_eq!(stdout, "near\n", "{script}: {stderr}");
    }
}

#[test]
fn an_alias_can_be_in_the_home_folder_or_name_a_whole_file() {
    let (home, project) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (home, project) = (home.path(), project.path());
    fs::create_dir(home.join("shared")).unwrap();
    fs::write(home.join("shared/pears.luau"), "return 3").unwrap();
    let aliases = r#"{ "aliases": { "home": "~/shared", "file": "~/shared/pears.luau" } }"#;
    fs::write(project.join(".luaurc"), aliases).unwrap();
    fs::write(
        project.join("main.luau"),
        "print(require('@home/pears'), require('@file'))",
    )
    .unwrap();

    let variables = [("HOME", home), ("USERPROFILE", home)];
    let (stdout, stderr) = run_with(project, Path::new("main.luau"), &variables);
    assert_eq!(stdout.trim_end(), "3\t3", "{stderr}");
}

/// As for the system and in Lute.
#[cfg(unix)]
#[test]
fn an_absolute_alias_that_leads_above_the_root_stays_in_it() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    let folder = dir.to_str().unwrap();
    let aliases = serde_json::json!({ "aliases": { "shop": format!("/..{folder}") } });
    fs::write(dir.join(".luaurc"), aliases.to_string()).unwrap();
    fs::write(dir.join("main.luau"), "print(require('@shop/pears'))").unwrap();
    fs::write(dir.join("pears.luau"), "return 3").unwrap();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    assert_eq!(stdout, "3\n", "{stderr}");
}

/// `@std/test` itself loads this file as `@self/env`.
#[test]
fn a_file_of_the_library_is_one_module() {
    let dir = TempDir::new().unwrap();
    let main = "require('@std/test').case('pears', function() end)
        print(#require('@std/test/env').anonymous)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let (stdout, stderr) = run(dir.path(), Path::new("main.luau"));
    assert_eq!(stdout.trim_end(), "1", "{stderr}");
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

/// On Windows and most Macs all of these names are one file.
#[test]
fn names_in_another_case_are_one_module_if_they_are_one_file() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("fruit")).unwrap();
    // A capital sigma has two small forms, and the second is for the end of a word.
    let pears = "fruit/a\u{3c3}";
    let real_path = |name: &str| fs::canonicalize(dir.join(format!("{name}.luau")));
    fs::write(dir.join(format!("{pears}.luau")), "return {}").unwrap();

    for name in ["FRUIT/A\u{3a3}", "Fruit/a\u{3c3}", "fruit/a\u{3c2}"] {
        let main = format!(
            "local pears = require('./{pears}')
            local found, module = pcall(require, './{name}')
            print(if found then module == pears else 'not found')"
        );
        fs::write(dir.join("main.luau"), main).unwrap();
        let expected = match real_path(name) {
            Ok(path) => (path == real_path(pears).unwrap()).to_string(),
            Err(_) => "not found".to_owned(),
        };
        for script in ["main.luau", "MAIN.luau"] {
            if dir.join(script).exists() {
                let (stdout, stderr) = run(dir, Path::new(script));
                assert_eq!(stdout.trim_end(), expected, "{script}, {name}: {stderr}");
            }
        }
    }
}

/// Windows has more ways to write a path. All of these lead to the same folder.
#[cfg(windows)]
#[test]
fn a_script_loads_its_files_however_windows_writes_the_path() {
    use std::path::{Component, Prefix};

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    let main = r"local red = require('@red')
        print(red == require('./fruit/red') and red == require('@full'))";
    let absolute_module = dir.join("fruit/red").to_str().unwrap().replace('\\', "/");
    let aliases =
        serde_json::json!({ "aliases": { "red": r".\fruit\red", "full": absolute_module } });
    let aliases = aliases.to_string();
    fs::create_dir(dir.join("fruit")).unwrap();
    fs::write(dir.join("main.luau"), main).unwrap();
    fs::write(dir.join("fruit/red.luau"), "return {}").unwrap();
    fs::write(dir.join(".luaurc"), aliases).unwrap();

    let absolute_script = dir.join("main.luau").to_str().unwrap().to_owned();
    let mut scripts = vec![absolute_script.clone(), r".\main.luau".into()];
    let verbatim = fs::canonicalize(&absolute_script).unwrap();
    scripts.push(verbatim.to_str().unwrap().to_owned());
    if let Some(Component::Prefix(prefix)) = dir.components().next()
        && let Prefix::Disk(letter) = prefix.kind()
    {
        // In the current directory of the drive, and on the current drive.
        scripts.push(format!("{}:main.luau", char::from(letter)));
        scripts.push(absolute_script[2..].to_owned());
    }
    for script in scripts {
        let (stdout, stderr) = run(dir, Path::new(&script));
        assert_eq!(stdout.trim_end(), "true", "{script}: {stderr}");
    }
}

/// `sub/C:pears` is no path in `sub`, and none in the current directory of the drive either.
#[cfg(windows)]
#[test]
fn an_alias_cannot_lead_to_another_drive_from_inside_a_path() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    let drive = &dir.to_str().unwrap()[..2];
    let aliases = serde_json::json!({ "aliases": { "pears": format!("sub/{drive}pears") } });
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join(".luaurc"), aliases.to_string()).unwrap();
    fs::write(dir.join("main.luau"), "print(pcall(require, '@pears'))").unwrap();
    fs::write(dir.join("pears.luau"), "return 3").unwrap();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    assert!(stdout.starts_with("false"), "{stdout}{stderr}");
}

/// Half of a pair in UTF-16. Rust's standard library cannot make a path of it from the bytes that Luau has.
#[cfg(windows)]
#[test]
fn a_script_whose_path_is_not_utf_8_runs_but_loads_no_files() {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};

    let dir = TempDir::new().unwrap();
    let folder = dir.path().join(OsString::from_wide(&[0xd800]));
    fs::create_dir(&folder).unwrap();
    let main = "print('open') print(pcall(require, './pears'))";
    fs::write(folder.join("main.luau"), main).unwrap();
    fs::write(folder.join("pears.luau"), "return 3").unwrap();
    let (stdout, stderr) = run(dir.path(), &folder.join("main.luau"));
    assert!(stdout.starts_with("open"), "{stdout}{stderr}");
    assert!(stdout.contains("its own path is UTF-8"), "{stdout}{stderr}");
}

/// With another character in its place, the path could lead to another folder.
#[cfg(unix)]
#[test]
fn a_temporary_folder_that_is_not_utf_8_is_an_error() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    let main = "print(pcall(require('@lute/system').tmpdir))";
    fs::write(dir.join("main.luau"), main).unwrap();
    let variables = [("TMPDIR", Path::new(OsStr::from_bytes(b"/tmp/\xff")))];
    let (stdout, stderr) = run_with(dir, Path::new("main.luau"), &variables);
    assert!(stdout.starts_with("false"), "{stdout}{stderr}");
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
