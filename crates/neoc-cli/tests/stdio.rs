//! `@lute/io` with a reader that is late, and with input that is.
#![cfg(target_os = "linux")]

use std::{
    fs,
    io::{Read, Write, pipe},
    path::Path,
    process::{Command, Stdio},
};

use rustix::{
    fs::{OFlags, fcntl_setfl},
    pipe::fcntl_setpipe_size,
};
use tempfile::TempDir;

/// The most that the output takes without a reader.
const PIPE_SIZE: usize = 65536;

/// To run `main.luau` in this folder. A mistake would hold up all tests.
fn neoc(folder: &Path) -> Command {
    let mut neoc = Command::new("timeout");
    neoc.args(["20", env!("CARGO_BIN_EXE_neoc"), "-A", "main.luau"]);
    neoc.env_remove("NEOC_ALLOW").current_dir(folder);
    neoc
}

/// Runs this script until it has told an error, and only then reads what it writes. Once with an output that waits for its reader, and once with one that
/// refuses what it has no room for.
fn read_after_the_error(script: &str) -> [String; 2] {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("main.luau"), script).unwrap();
    [OFlags::empty(), OFlags::NONBLOCK].map(|flags| {
        let (mut reader, writer) = pipe().unwrap();
        // Some systems give less, and more to others.
        assert_eq!(fcntl_setpipe_size(&writer, PIPE_SIZE).unwrap(), PIPE_SIZE);
        fcntl_setfl(&writer, flags).unwrap();
        let mut neoc = neoc(dir.path())
            .stdout(writer)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut told = [0; 4];
        let errors = neoc.stderr.as_mut().unwrap();
        errors.read_exact(&mut told).unwrap();
        assert_eq!(&told, b"told");
        let mut text = String::new();
        reader.read_to_string(&mut text).unwrap();
        neoc.wait().unwrap();
        text
    })
}

#[test]
fn a_full_output_holds_up_only_the_coroutine_that_writes() {
    let texts = read_after_the_error(
        "local io, task = require('@lute/io'), require('@lute/task')
        for _, letter in { 'a', 'b', 'c' } do
            task.spawn(function() io.write(string.rep(letter, 300000)) io.write(string.upper(letter)) end)
        end
        error('told', 0)",
    );
    let whole = ["a", "b", "c"]
        .map(|letter| letter.repeat(300_000))
        .concat();
    for text in texts {
        assert_eq!(text.replace(['A', 'B', 'C'], ""), whole);
        let mut ends: Vec<_> = text.chars().filter(char::is_ascii_uppercase).collect();
        ends.sort_unstable();
        assert_eq!(ends, ['A', 'B', 'C']);
    }
}

/// The pipe is full before the first line is out of C's buffer, and the second one is printed while the thread waits for the reader.
#[test]
fn printed_lines_wait_for_the_reader_without_the_script() {
    let texts = read_after_the_error(
        "local io, task = require('@lute/io'), require('@lute/task')
        io.write(string.rep('a', 65536)) -- PIPE_SIZE
        print('first')
        task.spawn(io.write, 'behind it')
        task.wait(0.1)
        print('second')
        error('told', 0)",
    );
    for text in texts {
        assert_eq!(text.trim_start_matches('a'), "first\nsecond\nbehind it");
    }
}

#[test]
fn input_that_does_not_wait_is_waited_for() {
    let dir = TempDir::new().unwrap();
    let main = "print(require('@lute/io').read())";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    let (reader, mut writer) = pipe().unwrap();
    fcntl_setfl(&reader, OFlags::NONBLOCK).unwrap();
    let mut neoc = neoc(dir.path());
    let neoc = neoc.stdin(reader).stdout(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    writer.write_all(b"pears").unwrap();
    drop(writer);
    let output = neoc.wait_with_output().unwrap();
    assert_eq!(output.stdout, b"pears\n");
}
