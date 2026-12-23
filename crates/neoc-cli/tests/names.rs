//! Only Linux allows any bytes in the name of a folder, so this is not in the features.
#![cfg(target_os = "linux")]

use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt, process::Command};

use tempfile::TempDir;

#[test]
fn a_script_in_a_folder_that_is_not_utf_8_loads_no_file_of_another_folder() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join(OsStr::from_bytes(b"\xff"));
    let alike = dir.path().join("\u{fffd}");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&alike).unwrap();
    fs::write(folder.join("main.luau"), r#"require("./pears")"#).unwrap();
    fs::write(alike.join("pears.luau"), "return 3").unwrap();

    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    let output = neoc.arg(folder.join("main.luau")).output().unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("require is not supported"), "{error}");
}
