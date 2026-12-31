//! Names without an `@`, such as `require("std")`: they mean the alias of that name, which only a project has.

mod example_library;

use std::{fs, path::Path, process::Command};

use tempfile::TempDir;

/// Runs `main.luau` in this folder with these flags. Returns whether it succeeds, what it prints, and its error.
fn run(folder: &Path, flags: &[&str]) -> (bool, String, String) {
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("--no-prompt").args(flags).arg("main.luau");
    neoc.env_remove("NEOC_ALLOW").current_dir(folder);
    let output = neoc.output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap().replace("\r\n", "\n");
    (
        output.status.success(),
        text(output.stdout),
        text(output.stderr),
    )
}

/// A project with these files.
fn project_with(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().unwrap();
    for (file, text) in files {
        let file = dir.path().join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    dir
}

/// The files have the names, but no alias leads to them.
#[test]
fn a_bare_name_without_an_alias_is_an_error() {
    let main = "for _, name in { 'std', 'rust', 'lute', 'neoc' } do
            local loaded, problem = pcall(require, name)
            print(loaded, string.find(problem, `@{name} is not a valid alias`, 1, true) ~= nil)
        end";
    let project = project_with(&[
        ("main.luau", main),
        ("std.luau", "return 3"),
        ("rust/init.luau", "return 3"),
    ]);
    let (_, stdout, stderr) = run(project.path(), &[]);
    assert_eq!(stdout, "false\ttrue\n".repeat(4), "{stderr}");
}

#[test]
fn a_bare_name_is_the_module_of_its_alias() {
    let main = "local std = require('std')
        print(std == require('@std'), std == require('STD'), std == require('./shop').std)";
    let project = project_with(&[
        (".luaurc", r#"{ "aliases": { "std": "./installed/std" } }"#),
        ("installed/std/init.luau", "return {}"),
        ("shop.luau", "return { std = require('std') }"),
        ("main.luau", main),
    ]);
    let (_, stdout, stderr) = run(project.path(), &[]);
    assert_eq!(stdout, "true\ttrue\ttrue\n", "{stderr}");
}

/// Each of these would lead to a file if neoc took it for more than a name.
#[test]
fn what_is_no_bare_name_is_refused() {
    let main = r"for _, name in { 'std/fs', 'std\\fs', ' std', 'std ', '', '.', '..' } do
            local loaded, problem = pcall(require, name)
            print(loaded, string.find(problem, 'must start with a valid prefix', 1, true) ~= nil)
        end
        print(pcall(require, 'std\0'))";
    let project = project_with(&[
        (".luaurc", r#"{ "aliases": { "std": "./std" } }"#),
        ("std/init.luau", "return 3"),
        ("std/fs.luau", "return 3"),
        ("main.luau", main),
    ]);
    let (_, stdout, stderr) = run(project.path(), &[]);
    let expected =
        "false\ttrue\n".repeat(7) + "false\tthe path of a module cannot have a zero byte\n";
    assert_eq!(stdout, expected, "{stderr}");
}

#[test]
fn a_bare_name_works_in_another_vm_and_for_resolve_module() {
    let main = "local nursery = require('nursery')
        print(nursery.create_vm('./child').count())
        print(nursery.create_vm('std').count())
        local resolve = nursery.resolve_module
        print(resolve('std', '@./main.luau') == resolve('@std', '@./main.luau'))
        print((pcall(resolve, 'plums', '@./main.luau')))";
    let project = project_with(&[
        (
            ".luaurc",
            r#"{ "aliases": { "nursery": "./nursery", "std": "./installed/std" } }"#,
        ),
        (
            "installed/std/init.luau",
            "return { count = function() return 3 end }",
        ),
        ("child.luau", "return { count = require('std').count }"),
        ("plums.luau", "return 3"),
        ("main.luau", main),
    ]);
    example_library::write_package(&project.path().join("nursery"), "nursery");
    let (_, stdout, stderr) = run(project.path(), &["--allow", "nursery"]);
    assert_eq!(stdout, "3\n3\ntrue\nfalse\n", "{stderr}");
}

/// The permission is for the name of the package, which the alias does not change.
#[test]
fn a_bare_name_needs_the_permission_of_its_alias() {
    let project = project_with(&[(".luaurc", r#"{ "aliases": { "trees": "./nursery" } }"#)]);
    let project = project.path();
    example_library::write_package(&project.join("nursery"), "nursery");
    for name in ["trees", "@trees"] {
        fs::write(project.join("main.luau"), format!("require('{name}')")).unwrap();
        for flags in [&[][..], &["--allow", "trees"]] {
            let (succeeds, _, stderr) = run(project, flags);
            assert!(!succeeds, "{name} {flags:?}");
            let expected = "permission denied for module `nursery`";
            assert!(stderr.contains(expected), "{name} {flags:?}: {stderr}");
        }
        let (succeeds, _, stderr) = run(project, &["--allow", "nursery"]);
        assert!(succeeds, "{name}: {stderr}");
    }
}
