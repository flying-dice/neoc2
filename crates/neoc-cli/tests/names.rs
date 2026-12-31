//! Paths whose meaning depends on the system, the disk or the home folder. The features only have paths that are
//! the same everywhere.

mod example_library;

use std::{fs, path::Path, process::Command};

use tempfile::TempDir;

/// Runs `neoc` in the folder, with every module allowed. Returns what it prints, and its error.
fn run(folder: &Path, script: &Path) -> (String, String) {
    run_with(folder, script, &[])
}

/// The same with these environment variables.
fn run_with(folder: &Path, script: &Path, variables: &[(&str, &Path)]) -> (String, String) {
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("-A").arg(script).current_dir(folder);
    neoc.env_remove("NEOC_ALLOW");
    neoc.envs(variables.iter().copied());
    let output = neoc.output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (text(output.stdout), text(output.stderr))
}

#[test]
fn names_start_where_the_script_does() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir_all(dir.join("shop/deep")).unwrap();
    fs::write(
        dir.join("shop/main.luau"),
        "print(debug.info(1, 's')) print(require('./pears')) print(require('../plums'))",
    )
    .unwrap();
    for file in ["shop/pears.luau", "plums.luau"] {
        fs::write(dir.join(file), "return debug.info(1, 's')").unwrap();
    }

    for (folder, script, names) in [
        (
            ".",
            "shop/main.luau",
            ["./shop/main.luau", "./shop/pears.luau", "./plums.luau"],
        ),
        (
            "shop",
            "main.luau",
            ["./main.luau", "./pears.luau", "../plums.luau"],
        ),
        (
            "shop",
            "../shop/main.luau",
            ["../shop/main.luau", "../shop/pears.luau", "../plums.luau"],
        ),
        (
            "shop/deep",
            "../main.luau",
            ["../main.luau", "../pears.luau", "../../plums.luau"],
        ),
        (
            ".",
            "shop/deep/../main.luau",
            ["./shop/main.luau", "./shop/pears.luau", "./plums.luau"],
        ),
    ] {
        let (stdout, stderr) = run(&dir.join(folder), Path::new(script));
        assert_eq!(
            stdout,
            names.join("\n") + "\n",
            "{script} in {folder}: {stderr}"
        );
    }

    let names = ["shop/main.luau", "shop/pears.luau", "plums.luau"];
    let names = names.map(|name| dir.join(name).to_str().unwrap().replace('\\', "/"));
    let (stdout, stderr) = run(dir, &dir.join("shop/main.luau"));
    assert_eq!(stdout, names.join("\n") + "\n", "{stderr}");
}

#[test]
fn the_module_of_a_folder_above_has_two_slashes_in_its_name() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("shop")).unwrap();
    fs::write(dir.join("shop/main.luau"), "print(require('../'))").unwrap();
    fs::write(dir.join("init.luau"), "return debug.info(1, 's')").unwrap();

    for (folder, script, name) in [
        ("shop", "main.luau", "..//init.luau\n"),
        ("shop", "../shop/main.luau", "..//init.luau\n"),
        (".", "shop/main.luau", ".//init.luau\n"),
    ] {
        let (stdout, stderr) = run(&dir.join(folder), Path::new(script));
        assert_eq!(stdout, name, "{script} in {folder}: {stderr}");
    }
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
        assert!(stderr.contains("/real/main.luau:1: sold out"), "{stderr}");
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
    fs::create_dir_all(dir.join("fruit/sub")).unwrap();
    symlink(dir.join("far/shop"), dir.join("shop")).unwrap();
    symlink("sub", dir.join("far/shop/inner")).unwrap();
    fs::create_dir_all(dir.join("far/shop/sub/deep")).unwrap();
    symlink("sub/deep", dir.join("far/shop/deep")).unwrap();
    let main = "print(require('../../pears'))";
    fs::write(dir.join("far/shop/sub/main.luau"), main).unwrap();
    symlink(dir.join("fruit/sub"), dir.join("link")).unwrap();
    symlink(dir.join("far/shop"), dir.join("fruit/market")).unwrap();
    fs::write(dir.join("far/shop/main.luau"), "print(require('../pears'))").unwrap();
    fs::write(dir.join("far/pears.luau"), "return 'far'").unwrap();
    fs::write(dir.join("fruit/pears.luau"), "return 'fruit'").unwrap();
    fs::write(dir.join("pears.luau"), "return 'near'").unwrap();

    for (script, pears) in [
        ("shop/main.luau", "near"),
        ("fruit/../shop/main.luau", "near"),
        ("shop/sub/../main.luau", "near"),
        ("shop/inner/../main.luau", "near"),
        ("shop/deep/../main.luau", "near"),
        ("link/../market/main.luau", "fruit"),
    ] {
        let (stdout, stderr) = run(dir, Path::new(script));
        assert_eq!(stdout.trim_end(), pears, "{script}: {stderr}");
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

/// Rust gives such a `HOME` as it is.
#[cfg(unix)]
#[test]
fn an_empty_or_relative_home_folder_is_not_the_current_directory() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("shared")).unwrap();
    fs::write(dir.join("shared/pears.luau"), "return 3").unwrap();
    let aliases = r#"{ "aliases": { "home": "~/shared" } }"#;
    fs::write(dir.join(".luaurc"), aliases).unwrap();
    fs::write(
        dir.join("main.luau"),
        "print((pcall(require, '@home/pears')))",
    )
    .unwrap();

    for home in ["", "."] {
        let variables = [("HOME", Path::new(home))];
        let (stdout, stderr) = run_with(dir, Path::new("main.luau"), &variables);
        assert_eq!(stdout, "false\n", "{home}: {stderr}");
    }
}

/// As for the system.
#[cfg(unix)]
#[test]
fn an_absolute_alias_that_leads_above_the_root_stays_in_it() {
    let dir = TempDir::new().unwrap();
    let dir = &dir.path().join(r"fruit\red");
    fs::create_dir(dir).unwrap();
    // Rust shows a text as Luau reads it.
    let folder = format!("/..{}", dir.to_str().unwrap());
    let configuration = format!("return {{ luau = {{ aliases = {{ shop = {folder:?} }} }} }}");
    fs::write(dir.join(".config.luau"), configuration).unwrap();
    fs::write(dir.join("main.luau"), "print(require('@shop/pears'))").unwrap();
    fs::write(dir.join("pears.luau"), "return 3").unwrap();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    assert_eq!(stdout, "3\n", "{stderr}");
}

/// The package itself loads this file as `@self/stock`.
#[test]
fn a_file_of_a_package_is_one_module() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    let package = "neoc_packages/github.com/example/pears@v1.2.0";
    fs::create_dir_all(dir.join(package)).unwrap();
    let init = "local stock = require('@self/stock')
        return { add = function(name) table.insert(stock, name) end }";
    fs::write(dir.join(package).join("init.luau"), init).unwrap();
    fs::write(dir.join(package).join("stock.luau"), "return {}").unwrap();
    let aliases = format!(r#"{{ "aliases": {{ "pears": "./{package}" }} }}"#);
    fs::write(dir.join(".luaurc"), aliases).unwrap();
    let main = "require('@pears').add('conference')
        print(#require('@pears/stock'))";
    fs::write(dir.join("main.luau"), main).unwrap();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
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
fn names_in_another_case_are_one_module_if_the_system_gives_them_one_path() {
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

/// The system finds nothing by such a path, but it does from inside of the folder.
#[cfg(target_os = "linux")]
#[test]
fn a_script_in_a_folder_with_a_very_long_path_loads_its_files() {
    let dir = TempDir::new().unwrap();
    // The system could not open the library of a package by the long path either.
    example_library::write_package(&dir.path().join("nursery"), "nursery");
    example_library::write_cellar(&dir.path().join("cellar"));
    let script = r#"set -e
        name=$(printf 'a%.0s' $(seq 200))
        way=.
        for _ in $(seq 25); do mkdir $name; cd $name; way=$way/$name; done
        [ ${#PWD} -gt 4095 ]
        mkdir -p fruit shop real/sub
        ln -s real/sub link
        printf '{ "aliases": { "fruit": "./fruit", "nursery": "%s/nursery", "cellar": "%s/cellar" } }' "$1" "$1" > .luaurc
        echo 'return 3' > fruit/pears.luau
        mkdir -p "$1/fruit"
        echo 'return "wrong"' | tee "$1/fruit/pears.luau" > "$1/fruit/basket.luau"
        echo 'return { count = function() return require("./pears") end, move = require("@cellar/native").enter }' > fruit/basket.luau
        # Another file of the same name is where the script goes, also if another VM takes it there.
        echo 'local create = require("@nursery").create_vm
            create("./fruit/basket").move((select(2, ...)))
            print(create("./fruit/basket").count(), require("./fruit/pears"), require("@fruit/pears"))' > moves.luau
        echo 'return 4' > real/plums.luau
        echo 'print(require("./fruit/pears"), require("@fruit/pears"))' > main.luau
        echo 'print(require("../fruit/pears"), require("@fruit/pears"))' > shop/main.luau
        echo 'print("open") require("./plums")' > real/main.luau
        "$0" shop/../main.luau
        ! "$0" link/../main.luau
        "$0" -A moves.luau "$1"
        (cd shop; "$0" main.luau)
        # From outside, the way from the script is as long.
        cd "$1"
        echo "print(require('$way/fruit/pears'))" > outside.luau
        "$0" outside.luau"#;
    let mut shell = Command::new("bash");
    shell.env_remove("NEOC_ALLOW");
    shell.args(["-c", script, env!("CARGO_BIN_EXE_neoc")]);
    shell.arg(dir.path());
    let output = shell.current_dir(&dir).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout, "3\t3\nopen\n3\t3\t3\n3\t3\n3\n", "{stderr}");
    // It could find no files of its own, because the system does not say where the link leads.
    assert!(
        stderr.contains("require is not supported in this context"),
        "{stderr}"
    );
}

/// `sub/C:pears` is no path in `sub`, and none in the current directory of the drive either. Nor is `~/C:/shop`
/// one in the home folder.
#[cfg(windows)]
#[test]
fn an_alias_cannot_lead_to_another_drive_from_inside_a_path() {
    use std::path::{Component, Prefix};

    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    let Some(Component::Prefix(prefix)) = dir.components().next() else {
        panic!("{dir:?} is not absolute");
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return; // The folder is on a share, so there is no drive to lead to.
    };
    let letter = char::from(letter);
    let whole = dir.join("pears").to_str().unwrap().replace('\\', "/");
    let (_, behind_drive) = whole.split_once(':').unwrap();
    let aliases = serde_json::json!({ "aliases": {
        "sub": format!("sub/{letter}:pears"),
        "home": format!("~/{letter}:{behind_drive}"),
    } });
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join(".luaurc"), aliases.to_string()).unwrap();
    let main = "print((pcall(require, '@sub')), (pcall(require, '@home')))";
    fs::write(dir.join("main.luau"), main).unwrap();
    fs::write(dir.join("pears.luau"), "return 3").unwrap();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    assert_eq!(stdout.trim_end(), "false\tfalse", "{stderr}");
}

/// On Linux and Windows, because macOS refuses to make a folder with such a name.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_script_in_a_folder_that_is_not_utf_8_loads_the_files_next_to_it() {
    #[cfg(unix)]
    let odd: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![b'a', 0xff]);
    // The first half of a pair, and a second one that is not behind a first.
    #[cfg(windows)]
    let odd: std::ffi::OsString =
        std::os::windows::ffi::OsStringExt::from_wide(&[0xd83c, 0x61, 0xdf50, 0xe9]);

    let dir = TempDir::new().unwrap();
    let folder = dir.path().join(&odd);
    let alike = dir.path().join(&*odd.to_string_lossy());
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&alike).unwrap();
    let main = "print(require('./pears'))";
    fs::write(folder.join("main.luau"), main).unwrap();
    fs::write(folder.join("pears.luau"), "return 'mine'").unwrap();
    fs::write(alike.join("pears.luau"), "return 'of another folder'").unwrap();

    for (folder, script) in [
        (dir.path(), folder.join("main.luau")),
        (dir.path(), Path::new(&odd).join("main.luau")),
        (&folder, "main.luau".into()),
    ] {
        let (stdout, stderr) = run(folder, &script);
        assert_eq!(stdout.trim_end(), "mine", "{stderr}");
    }
}

/// On macOS, the system refuses such a name.
#[cfg(target_os = "linux")]
#[test]
fn the_stack_in_an_error_has_the_name_of_a_file_as_it_is() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let dir = TempDir::new().unwrap();
    example_library::write_package(&dir.path().join("nursery"), "nursery");
    let waits = "require('./nursery').wait() return 1";
    fs::write(dir.path().join(OsStr::from_bytes(b"\xff.luau")), waits).unwrap();
    let main = r"local _, problem = pcall(require, './\xff')
        print(string.find(problem, '\xff.luau:1', 1, true) ~= nil)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let shown = run(dir.path(), Path::new("main.luau"));
    assert_eq!(shown, ("true\n".to_owned(), String::new()));
}

/// Windows does not delete a folder that a program is in.
#[cfg(unix)]
#[test]
fn a_deleted_current_folder_is_not_the_one_where_neoc_started() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::create_dir(dir.join("gone")).unwrap();
    fs::write(dir.join("pears.luau"), "return 3").unwrap();
    example_library::write_package(&dir.join("nursery"), "nursery");
    example_library::write_cellar(&dir.join("cellar"));
    let script = "local cellar, nursery = require('./cellar/native'), require('./nursery')
        print((pcall(nursery.resolve_module, './pears', '@main.luau')))
        cellar.enter('gone')
        cellar.remove_folder('../gone')
        print((pcall(nursery.resolve_module, './pears', '@main.luau')))
        print(nursery.type_of_module('pears.luau'))";
    fs::write(dir.join("main.luau"), script).unwrap();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    assert_eq!(stdout, "true\nfalse\nnil\n", "{stderr}");
}

#[test]
fn a_file_has_no_types_by_the_path_of_a_folder() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    fs::write(dir.join("pears.luau"), "return 3").unwrap();
    example_library::write_package(&dir.join("nursery"), "nursery");
    let script = "local type_of_module = require('./nursery').type_of_module
        for _, path in { 'pears.luau', './pears.luau', 'pears.luau/', '' } do
            print(type_of_module(path) ~= nil)
        end";
    fs::write(dir.join("main.luau"), script).unwrap();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    assert_eq!(stdout, "true\ntrue\nfalse\nfalse\n", "{stderr}");
}

/// `resolve_module` also takes the folder of a module for its file.
#[test]
fn a_package_named_by_its_folder_gets_no_aliases_of_the_project() {
    let dir = TempDir::new().unwrap();
    let dir = dir.path();
    let package = "neoc_packages/github.com/example/plums@v1.2.0";
    fs::create_dir_all(dir.join(package)).unwrap();
    fs::write(dir.join(package).join("init.luau"), "return 3").unwrap();
    fs::write(dir.join("pears.luau"), "return 3").unwrap();
    let aliases = r#"{"aliases": {"pears": "./pears"}}"#;
    fs::write(dir.join(".luaurc"), aliases).unwrap();
    example_library::write_package(&dir.join("nursery"), "nursery");
    let script = format!(
        "local resolve = require('./nursery').resolve_module
        for _, from in {{ 'main.luau', '{package}/init.luau', '{package}' }} do
            print((pcall(resolve, '@pears', `@{{from}}`)))
        end"
    );
    fs::write(dir.join("main.luau"), script).unwrap();
    let (stdout, stderr) = run(dir, Path::new("main.luau"));
    assert_eq!(stdout, "true\nfalse\nfalse\n", "{stderr}");
}
