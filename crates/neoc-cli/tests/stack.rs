//! Whoever starts `neoc` decides how much stack its first thread has.

#![cfg(unix)]

use std::{fs, process::Command};

use tempfile::TempDir;

#[test]
fn a_nested_script_is_an_error_even_if_programs_get_little_stack() {
    let dir = TempDir::new().unwrap();
    let script = "local function f() ".repeat(2000);
    fs::write(dir.path().join("main.luau"), script).unwrap();
    let mut shell = Command::new("sh");
    shell.args(["-c", r#"ulimit -s 512 && exec "$0" main.luau"#]);
    let neoc = shell.arg(env!("CARGO_BIN_EXE_neoc")).current_dir(&dir);
    let output = neoc.output().unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with("main.luau:1:"), "{stderr}");
}
