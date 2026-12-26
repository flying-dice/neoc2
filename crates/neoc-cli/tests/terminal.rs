//! The questions of neoc, answered at a terminal. The features run it without one.

#![allow(clippy::disallowed_methods, reason = "no script waits for a test")]
#![cfg(unix)]

use std::{
    ffi::CString,
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, symlink},
    path::Path,
    process::{Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{Mode, OFlags},
    pty,
    termios::{Winsize, tcsetwinsize},
};
use tempfile::TempDir;

/// Enough rows for all questions, and columns for all lines.
const SCREEN: (u16, u16) = (50, 1000);

/// Runs `neoc main.luau` in the project `shop`.
fn run(dir: &Path, answers: &[&str]) -> String {
    run_on(SCREEN, dir, answers)
}

/// The same on a screen of any size, in rows and columns.
fn run_on(size: (u16, u16), dir: &Path, answers: &[&str]) -> String {
    let mut answers = answers.iter();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau");
    let shown = talk(neoc, dir, size, |shown, controller| {
        if shown.ends_with(b"> ") {
            let answer = answers.next().expect("there is one question too many");
            controller.write_all(answer.as_bytes()).unwrap();
        }
    });
    assert_eq!(answers.next(), None, "a question is missing");
    shown
}

/// Runs this command for `neoc` in `shop`, and calls `react` with all that the terminal has shown each time that there is
/// more. What that writes to the terminal is typed. Returns what the terminal showed in the end.
fn talk(
    neoc: Command,
    dir: &Path,
    size: (u16, u16),
    react: impl FnMut(&[u8], &mut File),
) -> String {
    talk_until_status(neoc, dir, size, react).0
}

/// The same, with the status of the command.
fn talk_until_status(
    mut neoc: Command,
    dir: &Path,
    (rows, columns): (u16, u16),
    mut react: impl FnMut(&[u8], &mut File),
) -> (String, ExitStatus) {
    /// Without anything new for this long, something waits for ever.
    const LONGEST_SILENCE: Timespec = Timespec {
        tv_sec: 30,
        tv_nsec: 0,
    };

    let (mut controller, path) = open_terminal();
    let terminal = rustix::fs::open(
        path,
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .unwrap();
    let terminal = File::from(terminal);
    let size = Winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(&terminal, size).unwrap();

    neoc.current_dir(dir.join("shop"));
    neoc.env_remove("NEOC_ALLOW");
    neoc.stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal);
    let mut child = neoc.spawn().unwrap();
    // The command holds the terminal open, and the end of the output would never come.
    drop(neoc);

    let mut shown = Vec::new();
    let mut part = [0; 1024];
    loop {
        let mut state = [PollFd::new(&controller, PollFlags::IN)];
        if poll(&mut state, Some(&LONGEST_SILENCE)).unwrap() == 0 {
            child.kill().unwrap();
            panic!("nothing happens: {}", String::from_utf8_lossy(&shown));
        }
        // Linux reports the end as an error.
        let Ok(size @ 1..) = controller.read(&mut part) else {
            break;
        };
        shown.extend(&part[..size]);
        react(&shown, &mut controller);
    }
    let status = child.wait().unwrap();
    (String::from_utf8(shown).unwrap(), status)
}

/// The end of a new terminal that types and sees what is shown, and the path of the other one.
fn open_terminal() -> (File, CString) {
    let controller = pty::openpt(pty::OpenptFlags::RDWR | pty::OpenptFlags::NOCTTY).unwrap();
    pty::grantpt(&controller).unwrap();
    pty::unlockpt(&controller).unwrap();
    let path = pty::ptsname(&controller, Vec::new()).unwrap();
    (File::from(controller), path)
}

/// For a script that goes on once a question is there, however long that takes: see [`tell_of_question`].
const WAIT_FOR_QUESTION: &str = "while not pcall(require, './asked') do task.wait(0.01) end";

/// Once this question is there, makes the module `asked`, which such a script can load from then on. Call this each time that the terminal shows more.
fn tell_of_question(dir: &Path, shown: &[u8], is_the_one: impl Fn(&str) -> bool) {
    let (new, asked) = (dir.join("asked"), dir.join("shop/asked.luau"));
    if shown.ends_with(b"> ") && is_the_one(&String::from_utf8_lossy(shown)) && !asked.exists() {
        fs::write(&new, "return true").unwrap();
        // The script never finds a part of it.
        fs::rename(new, asked).unwrap();
    }
}

/// A folder with the project `shop`.
fn shop(script: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    fs::create_dir(dir.path().join("shop")).unwrap();
    fs::write(dir.path().join("shop/main.luau"), script).unwrap();
    dir
}

#[test]
fn each_module_is_asked_for_once_per_run() {
    let script = "require('@lute/process') require('@lute/system')
        print(#{ require('@lute/process'), require('@lute/system') })";
    let dir = shop(script);
    let shown = run(dir.path(), &["o\n", "o\n"]);
    assert!(
        shown.contains("at main.luau:1   require('@lute/process')"),
        "{shown}"
    );
    assert!(shown.ends_with("2\r\n"), "{shown}");
    // The next run knows nothing of that.
    let shown = run(dir.path(), &["n\n"]);
    assert!(
        shown.contains("permission denied for module `@lute/process`"),
        "{shown}"
    );
}

#[test]
fn a_no_is_not_asked_about_again() {
    let dir = shop("for _ = 1, 2 do print(pcall(require, '@lute/process')) end");
    let shown = run(dir.path(), &["n\n"]);
    assert_eq!(shown.matches("permission denied").count(), 2, "{shown}");
}

#[test]
fn an_answer_counts_for_all_workers() {
    let dir = shop(
        "local task, vm = require('@lute/task'), require('@lute/vm')
        for name, answer in { yes = '@lute/system', no = '@lute/process' } do
            for _ = 1, 3 do
                task.spawn(function() print(name, (select(2, vm.create('./loads').load(answer)))) end)
            end
        end",
    );
    let worker = "return { load = function(name) return (pcall(require, name)) end }";
    fs::write(dir.path().join("shop/loads.luau"), worker).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau");
    let shown = talk(neoc, dir.path(), SCREEN, |shown, controller| {
        if shown.ends_with(b"> ") {
            let is_yes = shown.ends_with(b"Allow @lute/system? [n]o / allow [o]nce > ");
            let answer: &[u8] = if is_yes { b"o\n" } else { b"n\n" };
            controller.write_all(answer).unwrap();
        }
    });
    assert_eq!(shown.matches("A script wants").count(), 2, "{shown}");
    assert_eq!(shown.matches("yes\ttrue").count(), 3, "{shown}");
    assert_eq!(shown.matches("no\tfalse").count(), 3, "{shown}");
}

#[test]
fn a_worker_cannot_write_over_a_question() {
    let dir = shop(
        "local task, vm = require('@lute/task'), require('@lute/vm')
        local noisy = vm.create('./noisy')
        local function wait_for_more()
            local before = noisy.count()
            while noisy.count() < before + 5 do task.wait() end
        end
        wait_for_more()
        require('@lute/process')
        wait_for_more()",
    );
    let worker = "local task, count = require('@lute/task'), 0
        task.defer(function() while true do print('noise') count += 1 task.wait() end end)
        return { count = function() return count end }";
    fs::write(dir.path().join("shop/noisy.luau"), worker).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau");
    let mut is_answered = false;
    let shown = talk(neoc, dir.path(), SCREEN, |shown, controller| {
        // Without what holds the worker up, its lines can come before the end of the question.
        let mark = b"allow [o]nce > ";
        if !is_answered && shown.windows(mark.len()).any(|part| part == mark) {
            is_answered = true;
            thread::sleep(Duration::from_millis(300));
            controller.write_all(b"o\n").unwrap();
        }
    });
    let (before, question) = shown.split_once("A script wants").unwrap();
    let (question, after) = question.split_once("allow [o]nce > o\r\n").unwrap();
    assert!(
        before.contains("noise") && after.contains("noise"),
        "{shown}"
    );
    assert!(!question.contains("noise"), "{question}");
}

#[test]
fn a_question_without_an_answer_does_not_hold_up_the_end() {
    for (end, last) in [
        ("error('gave up')", "main.luau:6: gave up\r\n"),
        ("require('@lute/process').exit(0)", "[o]nce > \r\n"),
    ] {
        // Two workers, because the second waits for its turn to ask.
        let dir = shop(&format!(
            "local task, vm = require('@lute/task'), require('@lute/vm')
            for _, name in {{ '@lute/fs', '@lute/system' }} do
                task.spawn(vm.create('./loads').load, name)
            end
            {WAIT_FOR_QUESTION}
            {end}"
        ));
        let worker = "return { load = function(name) require(name) end }";
        fs::write(dir.path().join("shop/loads.luau"), worker).unwrap();
        let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
        neoc.args(["--allow", "@lute/process", "main.luau"]);
        let start = Instant::now();
        let shown = talk(neoc, dir.path(), SCREEN, |shown, _| {
            tell_of_question(dir.path(), shown, |_| true);
        });
        assert_eq!(shown.matches("A script wants").count(), 1, "{shown}");
        assert!(shown.ends_with(last), "{shown}");
        assert!(start.elapsed() < Duration::from_secs(4), "{shown}");
    }
}

/// The question holds the output, so the script waits to print, and the second worker for its turn to ask.
#[test]
fn a_worker_can_exit_while_all_others_wait_for_an_answer() {
    let dir = shop(&format!(
        "local task, vm = require('@lute/task'), require('@lute/vm')
        task.spawn(vm.create('./exits').exit)
        for _, name in {{ '@lute/fs', '@lute/system' }} do
            task.spawn(vm.create('./loads').load, name)
        end
        {WAIT_FOR_QUESTION}
        print('after the question')
        while true do end"
    ));
    let shop = dir.path().join("shop");
    let worker = "return { load = function(name) require(name) end }";
    fs::write(shop.join("loads.luau"), worker).unwrap();
    // A moment later, so that the script is at its `print`.
    let exits = format!(
        "local task, process = require('@lute/task'), require('@lute/process')
        return {{ exit = function() {WAIT_FOR_QUESTION} task.wait(0.3) process.exit(3) end }}"
    );
    fs::write(shop.join("exits.luau"), exits).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["--allow", "@lute/process", "main.luau"]);
    let start = Instant::now();
    let (shown, status) = talk_until_status(neoc, dir.path(), SCREEN, |shown, _| {
        tell_of_question(dir.path(), shown, |_| true);
    });
    assert_eq!(status.code(), Some(3), "{shown}");
    assert_eq!(shown.matches("A script wants").count(), 1, "{shown}");
    let (_, rest) = shown.split_once("[o]nce > ").unwrap();
    assert!(
        ["\r\n", "\r\nafter the question\r\n"].contains(&rest),
        "{shown}"
    );
    assert!(start.elapsed() < Duration::from_secs(4), "{shown}");
}

/// A question about another module is still open, which may never get an answer.
#[test]
fn a_no_counts_at_once_while_a_worker_asks() {
    let dir = shop(&format!(
        "local task, vm = require('@lute/task'), require('@lute/vm')
        local worker = vm.create('./loads')
        print(pcall(require, '@lute/system'))
        task.spawn(worker.load, '@lute/fs')
        {WAIT_FOR_QUESTION}
        pcall(require, '@lute/system')
        error('at once')"
    ));
    let worker = "return { load = function(name) require(name) end }";
    fs::write(dir.path().join("shop/loads.luau"), worker).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau");
    let mut is_answered = false;
    let shown = talk(neoc, dir.path(), SCREEN, |shown, controller| {
        if !is_answered && shown.ends_with(b"> ") {
            is_answered = true;
            controller.write_all(b"n\n").unwrap();
        }
        tell_of_question(dir.path(), shown, |text| text.contains("Allow @lute/fs?"));
    });
    assert_eq!(shown.matches("A script wants").count(), 2, "{shown}");
    assert!(shown.ends_with("main.luau:7: at once\r\n"), "{shown}");
}

/// The second worker waits for its turn before the third one does, and nobody ever answers its question.
#[test]
fn an_answer_counts_at_once_for_a_worker_behind_another_question() {
    let dir = shop(&format!(
        "local task, vm = require('@lute/task'), require('@lute/vm')
        local first, second, third = vm.create('./loads'), vm.create('./loads'), vm.create('./loads')
        task.spawn(first.load, '@lute/system')
        {WAIT_FOR_QUESTION}
        task.spawn(second.load, '@lute/fs')
        task.wait(0.1)
        third.load('@lute/system')
        error('loaded')"
    ));
    let worker = "return { load = function(name) require(name) end }";
    fs::write(dir.path().join("shop/loads.luau"), worker).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau");
    let mut is_answered = false;
    let shown = talk(neoc, dir.path(), SCREEN, |shown, controller| {
        tell_of_question(dir.path(), shown, |_| true);
        if !is_answered && shown.ends_with(b"> ") {
            is_answered = true;
            // If the others are not waiting by then, this tries nothing, but it does not fail.
            thread::sleep(Duration::from_secs(1));
            controller.write_all(b"o\n").unwrap();
        }
    });
    assert!(shown.ends_with("main.luau:8: loaded\r\n"), "{shown}");
}

/// The other one can read an answer after neoc has seen that there is one.
#[test]
fn a_question_ends_with_the_run_if_another_program_takes_the_answers() {
    let dir = shop(
        "local task, vm = require('@lute/task'), require('@lute/vm')
        task.spawn(vm.create('./loads').load, '@lute/fs')
        task.wait(1.5)
        error('gave up')",
    );
    let worker = "return { load = function(name) require(name) end }";
    fs::write(dir.path().join("shop/loads.luau"), worker).unwrap();
    let mut shell = Command::new("sh");
    let command = "exec 3<&0; cat <&3 > /dev/null & \"$0\" main.luau; kill $!";
    shell.args(["-c", command, env!("CARGO_BIN_EXE_neoc")]);
    let start = Instant::now();
    let shown = talk(shell, dir.path(), SCREEN, |shown, controller| {
        // This is no answer, so neoc asks again each time that it gets one.
        if shown.ends_with(b"> ") {
            controller.write_all(b"yes\n").unwrap();
        }
    });
    assert!(shown.contains("main.luau:4: gave up"), "{shown}");
    assert!(start.elapsed() < Duration::from_secs(5), "{shown}");
}

#[test]
fn an_answer_without_enter_is_a_no() {
    let dir = shop("print(pcall(require, '@lute/fs'))");
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau");
    let shown = talk(neoc, dir.path(), SCREEN, |shown, controller| {
        if shown.ends_with(b"> ") {
            // Ctrl+D sends it.
            controller.write_all(b"o\x04").unwrap();
            thread::sleep(Duration::from_millis(300));
            // If neoc still reads, the test must end too.
            controller.write_all(b"\n").unwrap();
        }
    });
    assert!(shown.contains("false"), "{shown}");
}

#[test]
fn a_question_that_was_given_up_takes_no_answer_of_the_next() {
    let dir = shop(
        "local vm = require('@lute/vm')
        print(pcall(function() vm.create('./gives_up') end))
        require('@lute/system')
        print('loaded')",
    );
    let shop = dir.path().join("shop");
    // A module cannot wait while it loads.
    let gives_up = "local task, vm = require('@lute/task'), require('@lute/vm')
        task.spawn(vm.create('./loads').load, '@lute/fs')
        while not pcall(require, './asked') do end
        error('gave up')";
    fs::write(shop.join("gives_up.luau"), gives_up).unwrap();
    let worker = "return { load = function(name) require(name) end }";
    fs::write(shop.join("loads.luau"), worker).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau");
    let mut is_answered = false;
    let shown = talk(neoc, dir.path(), SCREEN, |shown, controller| {
        tell_of_question(dir.path(), shown, |_| true);
        let is_second = String::from_utf8_lossy(shown).contains("Allow @lute/system?");
        if is_second && shown.ends_with(b"> ") && !is_answered {
            is_answered = true;
            controller.write_all(b"o\n").unwrap();
            // If the first takes the answer, the test must end too.
            thread::sleep(Duration::from_millis(500));
            controller.write_all(b"n\n").unwrap();
        }
    });
    assert_eq!(shown.matches("A script wants").count(), 2, "{shown}");
    assert!(shown.contains("gave up"), "{shown}");
    assert!(shown.contains("loaded\r\n"), "{shown}");
}

#[test]
fn an_answer_typed_before_the_question_does_not_count() {
    let script = "require('@lute/system')
        local start = os.clock()
        while os.clock() - start < 0.3 do end
        require('@lute/process') print('loaded')";
    let dir = shop(script);
    // Another answer, a line without its end, and more than the terminal holds, so that the rest only gets in once neoc
    // has dropped the first part.
    for typed_at_once in ["o\no\n", "o\no", &"o\n".repeat(10_000)] {
        let shown = run(dir.path(), &[typed_at_once, "n\n"]);
        // Nothing of it is shown behind the question, which could push that off the screen.
        assert!(
            shown.contains(
                "allow [o]nce > n\r\nmain.luau:4: permission denied for module `@lute/process`"
            ),
            "{shown}"
        );
    }
}

#[test]
fn the_question_shows_the_line_of_a_module_behind_a_link() {
    let dir = shop("require('./pears')");
    fs::write(dir.path().join("pears.luau"), "return\nrequire('@lute/fs')").unwrap();
    symlink("../pears.luau", dir.path().join("shop/pears.luau")).unwrap();
    let shown = run(dir.path(), &["n\n"]);
    assert!(
        shown.contains("at pears.luau:2   require('@lute/fs')"),
        "{shown}"
    );
}

#[test]
fn a_question_that_does_not_fit_is_a_no() {
    let dir = shop("require('@lute/fs')");
    // The last line takes 38 characters, and the cursor one more.
    let shown = run_on((2, 19), dir.path(), &[]);
    assert!(shown.contains("the terminal is too small"), "{shown}");
    assert!(!shown.contains("Allow @lute/fs?"), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
    let shown = run_on((3, 13), dir.path(), &["o\n"]);
    assert!(shown.contains("Allow @lute/fs?"), "{shown}");
    assert!(!shown.contains("permission denied"), "{shown}");
}

#[test]
fn nobody_is_asked_if_the_output_could_come_later() {
    let dir = shop("print('loaded') require('@lute/process')");
    let neoc = env!("CARGO_BIN_EXE_neoc");
    for (redirection, asks) in [("| cat", false), ("> log", true), ("> /dev/null", true)] {
        let mut shell = Command::new("sh");
        shell.args(["-c", &format!("\"$0\" main.luau {redirection}"), neoc]);
        let shown = talk(shell, dir.path(), SCREEN, |shown, controller| {
            if shown.ends_with(b"> ") {
                controller.write_all(b"n\n").unwrap();
            }
        });
        assert_eq!(shown.contains("A script wants"), asks, "{shown}");
        assert!(shown.contains("permission denied"), "{shown}");
    }
}

#[test]
fn an_invalid_answer_repeats_the_whole_question() {
    let dir = shop("require('@lute/process') print('loaded')");
    let shown = run(dir.path(), &["yes\n", "o\n"]);
    assert_eq!(
        shown.matches("A script wants to load").count(),
        2,
        "{shown}"
    );
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

#[test]
fn nobody_is_asked_at_another_terminal() {
    let dir = shop("require('@lute/process')");
    let (mut other, path) = open_terminal();
    let mut shell = Command::new("sh");
    shell.args([
        "-c",
        "\"$0\" main.luau 2> \"$1\"",
        env!("CARGO_BIN_EXE_neoc"),
    ]);
    shell.arg(path.to_str().unwrap());
    // Else what is shown there is gone with the program.
    let _open = File::options()
        .write(true)
        .custom_flags(OFlags::NOCTTY.bits().cast_signed())
        .open(path.to_str().unwrap())
        .unwrap();
    let shown = talk(shell, dir.path(), SCREEN, |_, _| {});
    assert_eq!(shown, "");
    let mut part = [0; 1024];
    let size = other.read(&mut part).unwrap();
    let shown = String::from_utf8_lossy(&part[..size]);
    assert!(shown.contains("permission denied"), "{shown}");
}

#[test]
fn nobody_is_asked_at_a_terminal_with_unusual_settings() {
    let dir = shop("require('@lute/fs')");
    for setting in [
        "-icanon",
        "-echo",
        "-icrnl",
        "igncr",
        "inlcr",
        "-opost",
        "-onlcr",
        "ocrnl",
        "ocrnl onlret",
    ] {
        let mut shell = Command::new("sh");
        let command = format!("stty {setting} && \"$0\" main.luau");
        shell.args(["-c", &command, env!("CARGO_BIN_EXE_neoc")]);
        let shown = talk(shell, dir.path(), SCREEN, |_, _| {});
        assert!(
            shown.contains("the terminal has unusual settings"),
            "{setting}: {shown}"
        );
        assert!(shown.contains("permission denied"), "{setting}: {shown}");
        assert!(!shown.contains("[n]o"), "{setting}: {shown}");
    }
}

#[test]
fn what_was_typed_for_another_program_stays() {
    let dir = shop("require('@lute/fs')");
    let mut shell = Command::new("sh");
    // Each `dd` reads one key. After the first, the second one is there too.
    let command = "stty -icanon && echo ready && dd bs=1 count=1
        \"$0\" main.luau
        echo then $(dd bs=1 count=1)";
    shell.args(["-c", command, env!("CARGO_BIN_EXE_neoc")]);
    let mut is_typed = false;
    let shown = talk(shell, dir.path(), SCREEN, |shown, controller| {
        if !is_typed && shown.ends_with(b"ready\r\n") {
            controller.write_all(b"xy").unwrap();
            is_typed = true;
        }
    });
    assert!(shown.contains("permission denied"), "{shown}");
    assert!(shown.contains("then y"), "{shown}");
}

/// Not all systems have this setting.
#[cfg(target_os = "linux")]
#[test]
fn nobody_is_asked_in_capital_letters() {
    let dir = shop("require('@lute/fs')");
    let mut shell = Command::new("sh");
    shell.args([
        "-c",
        "stty olcuc && \"$0\" main.luau",
        env!("CARGO_BIN_EXE_neoc"),
    ]);
    let shown = talk(shell, dir.path(), SCREEN, |_, _| {});
    assert!(shown.contains("UNUSUAL SETTINGS"), "{shown}");
    assert!(!shown.contains("[N]O"), "{shown}");
}
