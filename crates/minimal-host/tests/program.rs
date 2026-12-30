//! What a package does with the program that runs it: writes in order, ends it, and reads its input. The package is the example
//! `ledger` of `neoc-module`.

#![cfg(target_os = "linux")]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::OnceLock,
    time::{Duration, Instant},
};

use serde_json::Value;
use tempfile::TempDir;

const MINIMAL: &str = env!("CARGO_BIN_EXE_minimal-host");
const TASKS: &str = env!("CARGO_BIN_EXE_tasks-host");
const FULL: &str = env!("CARGO_BIN_EXE_full-host");
const PROGRAM: &str = env!("CARGO_BIN_EXE_program-host");

/// Both have the functions of neoc that `ledger` wants.
const HOSTS: [&str; 2] = [PROGRAM, FULL];

/// Loads the package twice, from two files, so as two libraries with a queue each.
const BOTH: &str = "local ledger = require('./ledger') local journal = require('./journal')\n";

/// Builds the library and returns where Cargo says that it is, which depends on its settings.
fn library() -> &'static Path {
    static LIBRARY: OnceLock<PathBuf> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let output = Command::new(env!("CARGO"))
            .args(["build", "--package", "neoc-module", "--example", "ledger"])
            .arg("--message-format=json-render-diagnostics")
            .args(["--target-dir", concat!(env!("CARGO_TARGET_TMPDIR"), "/..")])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        assert!(output.status.success(), "the library did not build");
        let messages = serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Value>();
        let mut files = messages
            .map(Result::unwrap)
            .filter(|message| message["target"]["name"] == "ledger")
            .filter_map(|message| message["filenames"][0].as_str().map(PathBuf::from));
        files.next().expect("Cargo names the library")
    })
}

/// A folder with `main.luau`, and the package as `ledger` and as `journal`.
fn project(script: &str) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for name in ["ledger", "journal"] {
        let package = folder.path().join(name);
        fs::create_dir(&package).unwrap();
        let init = include_str!("../../neoc-module/examples/ledger.luau");
        fs::write(package.join("init.luau"), init).unwrap();
        let types = include_str!("../../neoc-module/examples/ledger-native.luau");
        fs::write(package.join("native.luau"), types).unwrap();
        fs::copy(library(), package.join("native.so")).unwrap();
    }
    fs::write(folder.path().join("main.luau"), script).unwrap();
    folder
}

/// With pipes for stdout and stderr.
fn host(program: &str, folder: &TempDir) -> Command {
    let mut host = Command::new(program);
    host.arg("main.luau")
        .env("NEOC_ALLOW", "ledger,journal")
        .current_dir(folder.path());
    host
}

fn run(program: &str, script: &str) -> Output {
    host(program, &project(script)).output().unwrap()
}

fn text(bytes: &[u8]) -> &str {
    str::from_utf8(bytes).unwrap()
}

#[test]
fn flush_output_keeps_the_order_of_what_is_printed_and_what_the_library_writes() {
    for program in HOSTS {
        let script = "local ledger = require('./ledger')
            print('one') ledger.say('two') print('three')";
        let output = run(program, script);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(text(&output.stdout), "one\ntwo\nthree\n");
        // The thread of the library writes it, usually before the end.
        let script = "local ledger = require('./ledger') print('one') ledger.queue('two')";
        let output = run(program, script);
        assert_eq!(text(&output.stdout), "one\ntwo\n");
        // Without it, what `print` has waits in C's buffer, as stdout is a pipe.
        let script = "local native = require('./ledger/native')
            print('one') native.say('two') print('three')";
        let output = run(program, script);
        assert_eq!(text(&output.stdout), "two\none\nthree\n");
    }
}

#[test]
fn exit_ends_the_program_and_nothing_is_lost() {
    for program in HOSTS {
        let script = format!(
            "{BOTH}journal.hold(60000)
            print('printed')
            journal.queue('queued')
            ledger.exit(7)
            print('never')"
        );
        let output = run(program, &script);
        assert_eq!(output.status.code(), Some(7), "{output:?}");
        assert_eq!(text(&output.stdout), "printed\nqueued\n");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

#[test]
fn a_hook_that_hangs_does_not_hold_up_exit_or_another_library() {
    for program in HOSTS {
        let script = format!(
            "{BOTH}ledger.hang()
            journal.hold(60000)
            journal.queue('queued')
            ledger.exit(3)"
        );
        let folder = project(&script);
        let start = Instant::now();
        let output = host(program, &folder).output().unwrap();
        let took = start.elapsed();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        assert_eq!(text(&output.stdout), "queued\n");
        // The 2 seconds that libraries get.
        assert!(took >= Duration::from_secs(2), "{took:?}");
        assert!(took < Duration::from_secs(20), "{took:?}");
    }
}

#[test]
fn the_normal_end_writes_out_what_is_queued() {
    for program in HOSTS {
        for (end, is_success) in [("", true), ("error('no')", false)] {
            let script = format!(
                "{BOTH}ledger.hold(60000) journal.hold(60000)
                ledger.queue('of the ledger')
                print('printed') {end}"
            );
            let output = run(program, &script);
            assert_eq!(output.status.success(), is_success, "{output:?}");
            assert_eq!(text(&output.stdout), "printed\nof the ledger\n");
        }
    }
}

#[test]
fn read_input_gets_what_comes_in_while_other_coroutines_go_on() {
    let script = "local ledger = require('./ledger')
        local function say(line) print(line) ledger.flush_output() end
        local is_reading = true
        local other = coroutine.create(function()
            say('before the first line')
        end)
        coroutine.resume(other)
        while true do
            local part = ledger.read_input()
            if part == nil then break end
            say(`got {part}`)
        end
        say(tostring(ledger.read_input()))";
    for program in HOSTS {
        let folder = project(script);
        let mut command = host(program, &folder);
        let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = pipes.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut line = || {
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            line
        };
        assert_eq!(line(), "before the first line\n");
        // One after the other, so that each read gets one line.
        for sent in ["pears\n", "plums\n"] {
            input.write_all(sent.as_bytes()).unwrap();
            assert_eq!(line(), format!("got {sent}"));
            assert_eq!(line(), "\n");
        }
        drop(input);
        assert_eq!(line(), "nil\n");
        assert!(child.wait().unwrap().success());
    }
}

/// A function for tasks would need more offers, so a coroutine that reads stands beside the main one.
#[test]
fn a_coroutine_that_reads_does_not_hold_up_the_script() {
    let script = "local ledger = require('./ledger')
        local reader = coroutine.create(function()
            print(`got {ledger.read_input()}`)
        end)
        coroutine.resume(reader)
        print('goes on')
        ledger.flush_output()";
    let folder = project(script);
    let mut command = host(PROGRAM, &folder);
    let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = pipes.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    assert_eq!(line, "goes on\n");
    input.write_all(b"pears").unwrap();
    drop(input);
    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "got pears\n");
    assert!(child.wait().unwrap().success());
}

/// Not even begun, or it would take what the next one gets.
#[test]
fn where_a_script_cannot_wait_nothing_is_read() {
    let script = "local ledger = require('./ledger')
        local list = setmetatable({}, { __index = function() return ledger.read_input() end })
        print(pcall(function() return list.first end))
        print(`got {ledger.read_input()}`)";
    let folder = project(script);
    fs::write(folder.path().join("input"), "pears").unwrap();
    let stdin = fs::File::open(folder.path().join("input")).unwrap();
    let output = host(PROGRAM, &folder).stdin(stdin).output().unwrap();
    let shown = text(&output.stdout);
    assert!(
        shown.starts_with("false\t") && shown.contains("attempt to yield"),
        "{output:?}"
    );
    assert!(shown.ends_with("got pears\n"), "{output:?}");
}

#[test]
fn read_input_raises_what_the_system_says() {
    let folder = project("require('./ledger').read_input()");
    // A folder can be opened, and not read.
    let stdin = fs::File::open(folder.path()).unwrap();
    let output = host(PROGRAM, &folder).stdin(stdin).output().unwrap();
    assert!(!output.status.success(), "{output:?}");
    let error = text(&output.stderr);
    assert!(error.contains("Is a directory"), "{error}");
}

#[test]
fn a_host_without_these_offers_refuses_the_package_by_its_needs_before_it_opens_the_library() {
    let folder = project("require('./ledger')");
    let package = folder.path().join("ledger");
    let manifest = r#"return { native = { needs = { "exit", "flush_output", "read_input" } } }"#;
    fs::write(package.join("loom.config.luau"), manifest).unwrap();
    fs::write(package.join("native.so"), "damaged").unwrap();
    for program in [MINIMAL, TASKS] {
        let output = host(program, &folder).output().unwrap();
        let error = text(&output.stderr);
        let refusal =
            "it needs what is not offered by this program: `exit`, `flush_output`, `read_input`";
        assert!(
            !output.status.success() && error.contains(refusal),
            "{error}"
        );
    }
}

#[test]
fn a_host_without_these_offers_refuses_the_library_by_its_functions() {
    let script = "require('./ledger')";
    for program in [MINIMAL, TASKS] {
        let output = run(program, script);
        let error = text(&output.stderr);
        let expected = "'flush_output' is not offered by this program";
        assert!(
            !output.status.success() && error.contains(expected),
            "{error}"
        );
    }
}
