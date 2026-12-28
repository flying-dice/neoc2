//! The questions of neoc, answered at a terminal. The features run it without one.
#![cfg(unix)]

use std::{
    ffi::CString,
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, symlink},
    path::Path,
    process::Command,
};

use rustix::{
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
    mut neoc: Command,
    dir: &Path,
    (rows, columns): (u16, u16),
    mut react: impl FnMut(&[u8], &mut File),
) -> String {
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
    // Linux reports the end as an error.
    while let Ok(size @ 1..) = controller.read(&mut part) {
        shown.extend(&part[..size]);
        react(&shown, &mut controller);
    }
    child.wait().unwrap();
    String::from_utf8(shown).unwrap()
}

/// The end of a new terminal that types and sees what is shown, and the path of the other one.
fn open_terminal() -> (File, CString) {
    let controller = pty::openpt(pty::OpenptFlags::RDWR | pty::OpenptFlags::NOCTTY).unwrap();
    pty::grantpt(&controller).unwrap();
    pty::unlockpt(&controller).unwrap();
    let path = pty::ptsname(&controller, Vec::new()).unwrap();
    (File::from(controller), path)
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
        shown.contains("at ./main.luau:1   require('@lute/process')"),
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
                "allow [o]nce > n\r\n./main.luau:4: permission denied for module `@lute/process`"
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
        shown.contains("at ./pears.luau:2   require('@lute/fs')"),
        "{shown}"
    );
}

/// The source chooses the name of the script, whose own third line asks for nothing.
#[test]
fn a_loaded_source_does_not_pass_for_a_line_of_the_script() {
    let dir = shop(
        "local luau = require('@lute/luau')
        local source = '\\n\\nrequire(\"@lute/process\")'
        print('a line of the script') luau.load(luau.compile(source), '@./main.luau')()",
    );
    let shown = run(dir.path(), &["o\n", "n\n"]);
    let place = "at ./main.luau:3, or source that a script has loaded under this name";
    assert!(shown.contains(place), "{shown}");
    assert!(!shown.contains("a line of the script')"), "{shown}");
}

/// A VM remembers the names of 1,000 sources. After that, each name may be one that a script has made up.
#[test]
fn after_very_many_loaded_sources_any_place_can_be_one() {
    let dir = shop(
        "local luau = require('@lute/luau')
        for name = 1, 2000 do luau.load(luau.compile(''), `@{name}`) end
        require('@lute/process')",
    );
    let shown = run(dir.path(), &["o\n", "n\n"]);
    let place = "at ./main.luau:3, or source that a script has loaded under this name";
    assert!(shown.contains(place), "{shown}");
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
fn the_question_for_a_native_module_shows_where_it_is_from() {
    let dir = shop("require('./pears/native')");
    native_module(&dir.path().join("shop/pears"));
    let shown = run(dir.path(), &["n\n"]);
    assert!(shown.contains("  from pears/native.luau\r\n"), "{shown}");
    // Its last three lines, and one less.
    let shown = run_on((3, 60), dir.path(), &["n\n"]);
    assert!(shown.contains("Allow pears?"), "{shown}");
    let shown = run_on((2, 60), dir.path(), &[]);
    assert!(shown.contains("the terminal is too small"), "{shown}");
}

/// Not in the home folder, and not in the library.
#[test]
fn the_question_for_a_native_module_shows_that_a_strange_folder_is_a_folder() {
    for folder in ["~", "@lute"] {
        let dir = shop(&format!("require('./{folder}/pears/native')"));
        native_module(&dir.path().join("shop").join(folder).join("pears"));
        let shown = run(dir.path(), &["n\n"]);
        let place = format!("  from ./{folder}/pears/native.luau\r\n");
        assert!(shown.contains(&place), "{shown}");
    }
}

#[test]
fn nobody_is_asked_for_a_native_module_that_needs_another_name() {
    let dir = shop("require('./my pears/native')");
    native_module(&dir.path().join("shop/my pears"));
    let shown = run(dir.path(), &[]);
    assert!(!shown.contains("A script wants"), "{shown}");
    assert!(shown.contains("so rename its folder"), "{shown}");
}

/// Without a permission, neoc does not open the library.
fn native_module(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("native.luau"), "return nil").unwrap();
    fs::write(folder.join(neoc_module::files::library()), "").unwrap();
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

/// It could print something over the question.
#[test]
fn nobody_is_asked_once_there_is_another_vm() {
    let script = "require('@lute/system')
        require('@lute/vm').create('./pears')
        print(pcall(require, '@lute/system'))
        require('@lute/process')";
    let dir = shop(script);
    // This one is not asked about either.
    let pears = "return { refused = pcall(require, '@lute/fs'), found = require('@lute/system') }";
    fs::write(dir.path().join("shop/pears.luau"), pears).unwrap();
    let shown = run(dir.path(), &["o\n"]);
    assert!(shown.contains("true"), "{shown}");
    assert!(
        shown.contains("main.luau:4: permission denied for module `@lute/process`"),
        "{shown}"
    );
}

/// Its read would get the answer.
#[test]
fn nobody_is_asked_while_the_script_reads() {
    let dir = shop(
        "local io, task = require('@lute/io'), require('@lute/task')
        task.spawn(function() print('got', io.read()) end)
        task.wait(0.1)
        require('@lute/process')",
    );
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["--allow", "@lute/io", "main.luau"]);
    let mut has_typed = false;
    let shown = talk(neoc, dir.path(), SCREEN, |shown, controller| {
        let is_denied = String::from_utf8_lossy(shown).contains("permission denied");
        if is_denied && !has_typed {
            controller.write_all(b"pears\n").unwrap();
            has_typed = true;
        }
    });
    assert!(!shown.contains("A script wants"), "{shown}");
    assert!(shown.contains("got\tpears"), "{shown}");
}

/// Also a program that it has started could get it, and those that go on after the end of that one.
#[test]
fn nobody_is_asked_once_a_program_can_read() {
    let dir = shop(
        "require('@lute/system')
        require('@lute/process').system('exec 3<&0; (read answer; echo got $answer) <&3 &', { stdio = 'inherit' })
        print(pcall(require, '@lute/fs'))",
    );
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["--allow", "@lute/process", "main.luau"]);
    let mut typed = 0;
    let shown = talk(neoc, dir.path(), SCREEN, |shown, controller| {
        let shown = String::from_utf8_lossy(shown);
        let signs = ["[o]nce > ", "permission denied"];
        if signs.get(typed).is_some_and(|sign| shown.contains(sign)) {
            controller.write_all(b"o\n").unwrap();
            typed += 1;
        }
    });
    assert_eq!(shown.matches("A script wants").count(), 1, "{shown}");
    assert!(shown.contains("wants to load @lute/system"), "{shown}");
    assert!(shown.contains("got o"), "{shown}");
}

#[test]
fn a_terminal_that_shows_nothing_holds_up_only_who_writes() {
    let dir = shop(
        "local io, task = require('@lute/io'), require('@lute/task')
        task.spawn(io.write, string.rep('hello world\\n', 90000))
        error('told', 0)",
    );
    let (mut controller, path) = open_terminal();
    let terminal = File::options()
        .write(true)
        .custom_flags(OFlags::NOCTTY.bits().cast_signed())
        .open(path.to_str().unwrap())
        .unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", "main.luau"]);
    neoc.current_dir(dir.path().join("shop"));
    let neoc = neoc.stdout(terminal).stderr(std::process::Stdio::piped());
    let mut child = neoc.spawn().unwrap();
    // It holds the terminal open.
    neoc.stdout(std::process::Stdio::null());
    let mut told = [0; 4];
    let errors = child.stderr.as_mut().unwrap();
    errors.read_exact(&mut told).unwrap();
    assert_eq!(&told, b"told");
    let mut shown = 0;
    let mut part = [0; 1 << 16];
    while let Ok(size @ 1..) = controller.read(&mut part) {
        shown += size;
    }
    // With a carriage return in each line.
    assert_eq!(shown, 90_000 * 13);
    child.wait().unwrap();
}
