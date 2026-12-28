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
    pipe::fcntl_getpipe_size,
};
use tempfile::TempDir;

/// To run `main.luau` in this folder. A mistake would hold up all tests.
fn neoc(folder: &Path) -> Command {
    let mut neoc = Command::new("timeout");
    neoc.args(["20", env!("CARGO_BIN_EXE_neoc"), "-A", "main.luau"]);
    neoc.env_remove("NEOC_ALLOW").current_dir(folder);
    neoc
}

/// Runs this script until it has told an error, and only then reads what it writes. Once with an output that waits for its reader, and once with one that
/// refuses what it has no room for. In the script, `PIPE_SIZE` is what the output takes without a reader.
fn read_after_the_error(script: &str) -> [String; 2] {
    let dir = TempDir::new().unwrap();
    [OFlags::empty(), OFlags::NONBLOCK].map(|flags| {
        let (mut reader, writer) = pipe().unwrap();
        // Each system can have another size, and refuse more.
        let size = fcntl_getpipe_size(&writer).unwrap().to_string();
        let script = script.replace("PIPE_SIZE", &size);
        fs::write(dir.path().join("main.luau"), script).unwrap();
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
        io.write(string.rep('a', PIPE_SIZE))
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

/// `luau.typeofModule("-")`, as in Lute. It needs the permission to read stdin too.
#[test]
fn the_type_of_a_module_can_come_from_the_input() {
    let dir = TempDir::new().unwrap();
    let main = "print(require('@lute/luau').typeofModule('-').head[1].tag)";
    fs::write(dir.path().join("main.luau"), main).unwrap();
    for (allowed, is_allowed) in [("@lute/luau,@lute/io", true), ("@lute/luau", false)] {
        let (reader, mut writer) = pipe().unwrap();
        let mut neoc = Command::new("timeout");
        neoc.args(["20", env!("CARGO_BIN_EXE_neoc"), "--allow", allowed]);
        neoc.arg("main.luau").current_dir(dir.path()).stdin(reader);
        neoc.env_remove("NEOC_ALLOW");
        neoc.stdout(Stdio::piped()).stderr(Stdio::piped());
        let neoc = neoc.spawn().unwrap();
        // Without the permission nobody waits for the end of the input, which comes after this.
        if is_allowed {
            writer.write_all(b"--!strict\nreturn 3").unwrap();
            drop(writer);
            let output = neoc.wait_with_output().unwrap();
            assert_eq!(output.stdout, b"number\n");
        } else {
            let output = neoc.wait_with_output().unwrap();
            let problem = String::from_utf8(output.stderr).unwrap();
            assert!(problem.contains("@lute/io"), "{problem}");
            assert_eq!(output.stdout, b"");
        }
    }
}

/// Otherwise the last read would never end, as in Lute.
#[test]
fn a_file_is_closed_if_its_coroutine_does_not_get_it() {
    let dir = TempDir::new().unwrap();
    let made = Command::new("mkfifo").arg(dir.path().join("pipe")).status();
    assert!(made.unwrap().success());
    let cases = [
        ("while it opens", "coroutine.close(open_to_write()) local reads = fs.open('pipe')"),
        (
            "when it has its turn already",
            "local writes = open_to_write()
            task.spawn(function() reader = fs.open('pipe') end)
            local stop = os.clock() + 0.3
            task.defer(function() while os.clock() < stop do end end)
            task.defer(function() coroutine.close(writes) end)
            while not reader do task.wait() end
            local reads = reader",
        ),
        (
            "and it runs something else",
            "local writes = open_to_write()
            coroutine.close(writes)
            task.defer(writes, function() coroutine.yield() coroutine.yield() end)
            coroutine.resume(writes)
            local reads = fs.open('pipe')",
        ),
        (
            "in a metamethod",
            "task.spawn(function()
                local opens = setmetatable({}, { __index = function() return fs.open('pipe', 'w') end })
                pcall(function() return opens.now end)
                task.wait(0.1)
            end)
            local reads = fs.open('pipe')",
        ),
    ];
    for (case, script) in cases {
        let script = format!(
            "local fs, task = require('@lute/fs'), require('@lute/task')
            local reader
            local function open_to_write() return task.spawn(function() fs.open('pipe', 'w') coroutine.yield() end) end
            {script}
            print(#fs.read(reads))"
        );
        fs::write(dir.path().join("main.luau"), script).unwrap();
        let output = neoc(dir.path()).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "0\n",
            "{case}: {output:?}"
        );
    }
}
