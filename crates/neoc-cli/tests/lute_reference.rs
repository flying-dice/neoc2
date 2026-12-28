//! Compares what scripts print on neoc with what they printed on the real Lute 1.0.0. `tests/lute-1.0.0` has the scripts, and Lute's
//! output next to them. Nothing here can write that output: it only comes from Lute.

use std::{collections::HashMap, env, fs, path::Path, process::Command};

use tempfile::TempDir;

const DIR: &str = "tests/lute-1.0.0";

#[test]
fn time_gives_what_it_gives_in_lute() {
    compare("time");
}

#[test]
fn crypto_gives_what_it_gives_in_lute() {
    compare("crypto");
}

#[test]
fn odd_trees_loaded_sources_and_options_are_those_of_lute() {
    compare("luau");
}

#[test]
fn generated_trees_are_those_of_lute() {
    compare("luau-trees");
}

#[test]
fn modules_are_found_as_in_lute() {
    compare("luau-resolve");
}

/// Lute follows links on Windows.
#[cfg(unix)]
#[test]
fn modules_behind_links_are_missing_as_in_lute() {
    compare("luau-resolve-links");
}

#[test]
fn modules_have_the_types_that_they_have_in_lute() {
    compare("luau-types");
}

#[test]
fn files_have_the_names_that_they_have_in_lute() {
    compare("names");
}

/// The system decides some of them, such as why a folder cannot be removed like a file, and Lute printed these on Linux.
#[cfg(target_os = "linux")]
#[test]
fn errors_of_fs_are_those_of_lute() {
    compare("fs-errors");
}

/// With programs of Linux that change the times and permissions of a file.
#[cfg(target_os = "linux")]
#[test]
fn fs_does_what_it_does_in_lute() {
    compare("fs");
}

/// A shell runs most of the programs, and some of the reasons are those of the system.
#[cfg(target_os = "linux")]
#[test]
fn programs_run_as_in_lute() {
    compare("process");
}

/// With programs, which libuv notices in another order on Windows. Lute printed these on Linux.
#[cfg(target_os = "linux")]
#[test]
fn what_has_finished_comes_in_the_order_of_lute() {
    compare("order");
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// Nearly each line is `expression => result`, and the expression says which line a difference is for. Any other line counts as a whole.
fn compare(name: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(DIR);
    // Some of them write into the folder that they run in, and some look for the others.
    let temporary_scripts = TempDir::new().unwrap();
    // One looks for this folder by its name.
    let scripts = temporary_scripts.path().join("lute-1.0.0");
    copy_folder(&dir, &scripts);
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", &format!("{name}.luau")])
        .current_dir(&scripts);
    let temporary = TempDir::new().unwrap();
    // The folder of a package, because no configuration above one counts.
    let package = neoc_packages::path_of_release("lute/reference@v1.0.0");
    let folder = temporary.path().join(neoc_packages::from_project(&package));
    fs::create_dir_all(&folder).unwrap();
    assert!(
        cfg!(windows) || !folder.to_string_lossy().contains('\\'),
        "Lute would read the `\\` in {folder:?} as a `/`"
    );
    for variable in ["TMPDIR", "TMP", "TEMP"] {
        neoc.env(variable, &folder);
    }
    let output = neoc.env_remove("NEOC_ALLOW").output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let printed = String::from_utf8(output.stdout).unwrap();

    let read = |file: String| fs::read_to_string(dir.join(file)).unwrap();
    let (in_lute, differences) = (
        read(format!("{name}-expected.txt")),
        read(format!("{name}-differences.txt")),
    );
    let mut differences: HashMap<_, _> = (differences.lines())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| (expression(line), line))
        .collect();

    let mut wrong = vec![];
    for (line, in_lute) in printed.lines().zip(in_lute.lines()) {
        match differences.remove(expression(in_lute)) {
            Some(_) if line == in_lute => {
                wrong.push(format!("As in Lute now, so no difference: {line}"));
            }
            Some(expected) if line != expected => {
                wrong.push(format!("Difference: {expected}\nneoc: {line}"));
            }
            None if line != in_lute => wrong.push(format!("Lute: {in_lute}\nneoc: {line}")),
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    assert_eq!(printed.lines().count(), in_lute.lines().count());
    assert!(differences.is_empty(), "not printed: {differences:?}");
}

fn expression(line: &str) -> &str {
    line.split(" => ").next().unwrap_or(line)
}
