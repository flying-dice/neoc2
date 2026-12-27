//! `@lute/io` with a reader that is late, and with input that is.
#![cfg(target_os = "linux")]

use std::{
    fs,
    io::{Read, Write, pipe},
    path::Path,
    process::{Command, Stdio},
};

use tempfile::TempDir;

/// To run `main.luau` in this folder. A mistake would hold up all tests.
fn neoc(folder: &Path) -> Command {
    let mut neoc = Command::new("timeout");
    neoc.args(["20", env!("CARGO_BIN_EXE_neoc"), "-A", "main.luau"]);
    neoc.env_remove("NEOC_ALLOW").current_dir(folder);
    neoc
}

/// Runs this script until it has told an error, and only then reads what it writes.
fn read_after_the_error(script: &str) -> String {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("main.luau"), script).unwrap();
    let mut neoc = neoc(dir.path());
    let neoc = neoc.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut neoc = neoc.spawn().unwrap();
    let mut told = [0; 4];
    let errors = neoc.stderr.as_mut().unwrap();
    errors.read_exact(&mut told).unwrap();
    assert_eq!(&told, b"told");
    let output = neoc.wait_with_output().unwrap();
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_full_output_holds_up_only_the_coroutine_that_writes() {
    let text = read_after_the_error(
        "local io, task = require('@lute/io'), require('@lute/task')
        for _, letter in { 'a', 'b', 'c' } do
            task.spawn(function() io.write(string.rep(letter, 300000)) io.write(string.upper(letter)) end)
        end
        error('told', 0)",
    );
    let whole = ["a", "b", "c"]
        .map(|letter| letter.repeat(300_000))
        .concat();
    assert_eq!(text.replace(['A', 'B', 'C'], ""), whole);
    let mut ends: Vec<_> = text.chars().filter(char::is_ascii_uppercase).collect();
    ends.sort_unstable();
    assert_eq!(ends, ['A', 'B', 'C']);
}

/// The pipe is full before the line is out of C's buffer.
#[test]
fn a_printed_line_waits_for_the_reader_with_the_text_behind_it() {
    let text = read_after_the_error(
        "local io, task = require('@lute/io'), require('@lute/task')
        io.write(string.rep('a', 65536))
        print('line')
        task.spawn(io.write, 'behind it')
        error('told', 0)",
    );
    assert_eq!(text.trim_start_matches('a'), "line\nbehind it");
}

#[test]
fn input_that_does_not_wait_is_waited_for() {
    let dir = TempDir::new().unwrap();
    let main = "print(require('@lute/io').read())";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let (reader, mut writer) = pipe().unwrap();
    rustix::fs::fcntl_setfl(&reader, rustix::fs::OFlags::NONBLOCK).unwrap();
    let mut neoc = neoc(dir.path());
    let neoc = neoc.stdin(reader).stdout(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    writer.write_all(b"pears").unwrap();
    drop(writer);
    let output = neoc.wait_with_output().unwrap();
    assert_eq!(output.stdout, b"pears\n");
}
