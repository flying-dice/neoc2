//! Standard input that is late.
#![cfg(target_os = "linux")]

mod example_library;

use std::{
    fs,
    io::{Write, pipe},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use rustix::fs::{OFlags, fcntl_setfl};
use tempfile::TempDir;

#[test]
fn input_that_does_not_wait_is_waited_for() {
    let dir = TempDir::new().unwrap();
    example_library::write_package(&dir.path().join("ledger"), "ledger");
    let main = "print(require('./ledger').read_input())";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let (reader, mut writer) = pipe().unwrap();
    fcntl_setfl(&reader, OFlags::NONBLOCK).unwrap();
    // A mistake would hold up all tests.
    let mut neoc = Command::new("timeout");
    neoc.args(["20", env!("CARGO_BIN_EXE_neoc"), "-A", "main.luau"]);
    neoc.env_remove("NEOC_ALLOW").current_dir(dir.path());
    let neoc = neoc.stdin(reader).stdout(Stdio::piped()).spawn().unwrap();
    thread::sleep(Duration::from_millis(300));
    writer.write_all(b"pears").unwrap();
    drop(writer);
    let output = neoc.wait_with_output().unwrap();
    assert_eq!(output.stdout, b"pears\n");
}
