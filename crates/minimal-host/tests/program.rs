//! What a package does with the program that runs it: writes in order, ends it, and reads its input. The package is the example
//! `ledger` of `neoc-module`.

#![cfg(target_os = "linux")]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Output, Stdio},
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use tempfile::TempDir;

const MINIMAL: &str = env!("CARGO_BIN_EXE_minimal-host");
const TASKS: &str = env!("CARGO_BIN_EXE_tasks-host");
const FULL: &str = env!("CARGO_BIN_EXE_full-host");
const PROGRAM: &str = env!("CARGO_BIN_EXE_program-host");
const ASKING: &str = env!("CARGO_BIN_EXE_asking-host");

/// Both have the functions of neoc that `ledger` wants.
const HOSTS: [&str; 2] = [PROGRAM, FULL];

/// Loads the package twice, from two files, so as two libraries with a queue each.
const BOTH: &str = "local ledger = require('./ledger') local journal = require('./journal')\n";

fn library() -> &'static Path {
    static LIBRARY: OnceLock<PathBuf> = OnceLock::new();
    LIBRARY.get_or_init(|| built("ledger"))
}

/// Builds this example of `neoc-module` and returns where Cargo says that it is, which depends on its settings.
fn built(example: &str) -> PathBuf {
    let output = Command::new(env!("CARGO"))
        .args(["build", "--package", "neoc-module", "--example", example])
        .arg("--message-format=json-render-diagnostics")
        .args(["--target-dir", concat!(env!("CARGO_TARGET_TMPDIR"), "/..")])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    assert!(output.status.success(), "{example} did not build");
    let messages = serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Value>();
    let mut files = messages
        .map(Result::unwrap)
        .filter(|message| message["target"]["name"] == example)
        .filter_map(|message| message["filenames"][0].as_str().map(PathBuf::from));
    files.next().expect("Cargo names the library")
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
fn share_input_reads_nothing() {
    let script = "local ledger = require('./ledger')
        ledger.share_input()
        ledger.share_input()
        print(`got {ledger.read_input()}`)";
    for program in HOSTS {
        let folder = project(script);
        let mut command = host(program, &folder);
        let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = pipes.spawn().unwrap();
        // There before anything can read it, and the end comes right behind.
        child.stdin.take().unwrap().write_all(b"pears").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(text(&output.stdout), "got pears\n");
    }
}

#[test]
fn share_input_does_not_wait_for_a_read() {
    let script = "local ledger = require('./ledger')
        local reader = coroutine.create(function()
            print(`got {ledger.read_input()}`)
        end)
        coroutine.resume(reader)
        ledger.share_input()
        print('shared')
        ledger.flush_output()";
    for program in HOSTS {
        let folder = project(script);
        let mut command = host(program, &folder);
        let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = pipes.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (sender, lines) = mpsc::channel();
        // On a thread, so that a `share_input` that waits cannot hold up the test for ever.
        let reader = thread::spawn(move || {
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            sender.send(line).unwrap();
            let mut rest = String::new();
            output.read_to_string(&mut rest).unwrap();
            rest
        });
        let line = lines.recv_timeout(Duration::from_secs(60));
        if line.is_err() {
            child.kill().unwrap();
        }
        assert_eq!(line.as_deref(), Ok("shared\n"));
        input.write_all(b"pears").unwrap();
        drop(input);
        assert_eq!(reader.join().unwrap(), "got pears\n");
        assert!(child.wait().unwrap().success());
    }
}

#[test]
fn a_program_that_a_package_starts_gets_the_stdin() {
    let script = "local ledger = require('./ledger')
        print('before')
        ledger.start('cat')
        print('after')";
    for program in HOSTS {
        let folder = project(script);
        let mut command = host(program, &folder);
        let pipes = command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = pipes.spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"pears\n").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(text(&output.stdout), "before\npears\nafter\n");
    }
}

#[test]
fn a_host_without_these_offers_refuses_the_package_by_its_needs_before_it_opens_the_library() {
    let folder = project("require('./ledger')");
    let package = folder.path().join("ledger");
    let manifest = r#"return { native = { needs = { "exit", "flush_output", "read_input", "share_input" } } }"#;
    fs::write(package.join("loom.config.luau"), manifest).unwrap();
    fs::write(package.join("native.so"), "damaged").unwrap();
    for program in [MINIMAL, TASKS] {
        let output = host(program, &folder).output().unwrap();
        let error = text(&output.stderr);
        let refusal = "it needs what is not offered by this program: `exit`, `flush_output`, `read_input`, `share_input`";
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

/// How long any wait for `asking-host` may take.
const DEADLINE: Duration = Duration::from_secs(60);

/// A shell command that waits until there is this file, and gives up in the end, so that nothing is left behind.
fn until_there_is(file: &str) -> String {
    format!(
        "i=0; while [ ! -e {file} ] && [ $i -lt 6000 ]; do sleep 0.01; i=$((i+1)); done; [ -e {file} ]"
    )
}

/// `asking-host` with pipes, which is killed if it takes too long. It may load `ledger`, and `nursery`, which creates VMs. It asks about
/// `journal` and `diary`, which are `ledger` under other names.
struct Asking {
    folder: TempDir,
    child: Child,
    stdin: ChildStdin,
    parts: mpsc::Receiver<Vec<u8>>,
    /// What it has written to stderr until now.
    stderr: String,
    stdout: thread::JoinHandle<String>,
}

impl Asking {
    fn start(script: &str, worker: &str) -> Self {
        let folder = project(script);
        fs::write(folder.path().join("worker.luau"), worker).unwrap();
        let diary = folder.path().join("diary");
        fs::create_dir(&diary).unwrap();
        for file in ["native.luau", "native.so"] {
            fs::copy(folder.path().join("ledger").join(file), diary.join(file)).unwrap();
        }
        let nursery = folder.path().join("nursery");
        fs::create_dir(&nursery).unwrap();
        let init = include_str!("../../neoc-module/examples/nursery.luau");
        fs::write(nursery.join("init.luau"), init).unwrap();
        let types = include_str!("../../neoc-module/examples/nursery-native.luau");
        fs::write(nursery.join("native.luau"), types).unwrap();
        fs::copy(built("nursery"), nursery.join("native.so")).unwrap();

        let mut command = host(ASKING, &folder);
        command.env("NEOC_ALLOW", "ledger,nursery");
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let (sender, parts) = mpsc::channel();
        thread::spawn(move || {
            let mut part = [0; 1024];
            while let Ok(size @ 1..) = stderr.read(&mut part) {
                // Nobody listens once the test has failed.
                let _ = sender.send(part[..size].to_vec());
            }
        });
        let stdout = thread::spawn(move || {
            let mut text = String::new();
            stdout.read_to_string(&mut text).unwrap();
            text
        });
        Self {
            folder,
            child,
            stdin,
            parts,
            stderr: String::new(),
            stdout,
        }
    }

    fn fail(&mut self, problem: &str) -> ! {
        let _ = self.child.kill();
        panic!("{problem}: {}", self.stderr);
    }

    /// Waits for the question about this module.
    fn question(&mut self, module: &str) {
        let question = format!("allow {module}? ");
        while !self.stderr.ends_with(&question) {
            match self.parts.recv_timeout(DEADLINE) {
                Ok(part) => self.stderr += text(&part),
                Err(_) => self.fail(&format!("no question about {module}")),
            }
        }
    }

    fn answer(&mut self) {
        self.stdin.write_all(b"y\n").unwrap();
    }

    fn wait_for_file(&mut self, file: &str) {
        let start = Instant::now();
        while !self.folder.path().join(file).exists() {
            if start.elapsed() > DEADLINE {
                self.fail(&format!("no file {file}"));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Waits for the end, which has to be a good one. What it has written to stdout and to stderr.
    fn end(mut self) -> (String, String) {
        loop {
            match self.parts.recv_timeout(DEADLINE) {
                Ok(part) => self.stderr += text(&part),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => self.fail("it does not end"),
            }
        }
        let status = self.child.wait().unwrap();
        assert!(status.success(), "{status}: {}", self.stderr);
        (self.stdout.join().unwrap(), self.stderr)
    }
}

/// What the other VM does with `journal`, for the main one to print.
const TRIES_IN_ANOTHER_VM: &str = "local is_loaded, why = pcall(require, './diary/native')
    local result = if is_loaded then 'loaded' else tostring(why)
    return { result = function() return result end }";

#[test]
fn a_host_asks_in_every_vm() {
    let script = "local nursery = require('./nursery')
        require('./journal/native')
        print('loaded')
        print(nursery.create_vm('./worker').result())";
    let mut asking = Asking::start(script, TRIES_IN_ANOTHER_VM);
    for module in ["journal", "diary"] {
        asking.question(module);
        asking.answer();
    }
    assert_eq!(asking.end().0, "loaded\nloaded\n");
}

#[test]
fn an_answer_is_one_line_and_the_next_one_stays() {
    let script = "require('./journal/native')
        require('./diary/native')
        print(`loaded, and got {require('./ledger').read_input()}`)";
    let mut asking = Asking::start(script, "return {}");
    // All at once, before anything is asked.
    asking.stdin.write_all(b"y\ny\npears").unwrap();
    assert_eq!(asking.end().0, "loaded, and got pears\n");
}

#[test]
fn once_another_vm_has_shared_the_input_nobody_is_asked() {
    let script = "local nursery = require('./nursery')
        nursery.create_vm('./worker').share()
        print(pcall(require, './journal/native'))";
    let worker = "local ledger = require('./ledger')
        return { share = ledger.share_input }";
    // Also one that has nothing to call, and can have ended.
    let at_once = "require('./ledger').share_input() return {}";
    for (script, worker) in [
        (script.to_owned(), worker),
        (script.replace(".share()", ""), at_once),
    ] {
        let (stdout, stderr) = Asking::start(&script, worker).end();
        assert!(stdout.contains("cannot ask for journal"), "{stdout}");
        assert!(!stderr.contains("allow"), "{stderr}");
    }
}

#[test]
fn once_the_input_is_shared_nobody_is_asked_in_another_vm() {
    let script = "local nursery = require('./nursery')
        require('./ledger').share_input()
        print(nursery.create_vm('./worker').result())";
    let (stdout, stderr) = Asking::start(script, TRIES_IN_ANOTHER_VM).end();
    assert!(stdout.contains("cannot ask for diary"), "{stdout}");
    assert!(!stderr.contains("allow"), "{stderr}");
}

/// The other VM has its own thread, and shares while the main one waits for the answer. The files say how far it is. `start` of the
/// library, unlike that of the package, shares nothing.
#[test]
fn share_input_waits_for_the_question_that_is_being_asked() {
    let script = format!(
        "local nursery = require('./nursery')
        local shell = require('./ledger/native')
        nursery.create_vm('./worker')
        require('./journal/native')
        print('loaded')
        shell.start('{}')
        print(pcall(require, './diary/native'))",
        until_there_is("shared")
    );
    let worker = format!(
        "local shell = require('./ledger/native')
        require('./nursery/native').neoc.defer(function()
            shell.start('{} && : > calling')
            shell.neoc.share_input()
            shell.start(': > shared')
        end)
        return {{}}",
        until_there_is("go")
    );
    let mut asking = Asking::start(&script, &worker);
    asking.question("journal");
    fs::write(asking.folder.path().join("go"), "").unwrap();
    asking.wait_for_file("calling");
    // Time in which it would return, if it did not wait.
    thread::sleep(Duration::from_millis(200));
    if asking.folder.path().join("shared").exists() {
        asking.fail("share_input did not wait for the answer");
    }
    asking.answer();
    let (stdout, stderr) = asking.end();
    assert!(stdout.starts_with("loaded\n"), "{stdout}{stderr}");
    assert!(stdout.contains("cannot ask for diary"), "{stdout}");
    assert!(!stderr.contains("allow diary"), "{stderr}");
}
