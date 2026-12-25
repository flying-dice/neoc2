//! The questions of neoc, answered at a terminal. The features run it without one.
#![cfg(unix)]

use std::{
    ffi::CString,
    fs::{self, File, Permissions},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink},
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
    run_in("shop", dir, SCREEN, answers)
}

/// The same in any project and on a screen of any size, in rows and columns.
fn run_in(project: &str, dir: &Path, size: (u16, u16), answers: &[&str]) -> String {
    let mut answers = answers.iter();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.arg("main.luau");
    let shown = talk(neoc, project, dir, size, |shown, controller| {
        if shown.ends_with(b"> ") {
            let answer = answers.next().expect("there is one question too many");
            controller.write_all(answer.as_bytes()).unwrap();
        }
    });
    assert_eq!(answers.next(), None, "a question is missing");
    shown
}

/// Runs this command for `neoc` in the project, and calls `react` with all that the terminal has shown each time that there is
/// more. What that writes to the terminal is typed. Returns what the terminal showed in the end.
fn talk(
    mut neoc: Command,
    project: &str,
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

    neoc.current_dir(dir.join(project));
    neoc.env_remove("NEOC_ALLOW")
        .env("XDG_CONFIG_HOME", dir.join("configuration"));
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
fn shop(script: &str, project_file: Option<&str>) -> TempDir {
    let dir = TempDir::new().unwrap();
    // Answers do not count where others can write.
    fs::set_permissions(dir.path(), Permissions::from_mode(0o700)).unwrap();
    fs::create_dir(dir.path().join("shop")).unwrap();
    fs::write(dir.path().join("shop/main.luau"), script).unwrap();
    // So that none around the folder for temporary files counts.
    fs::write(dir.path().join("neoc.json"), "{}").unwrap();
    if let Some(text) = project_file {
        fs::write(dir.path().join("shop/neoc.json"), text).unwrap();
    }
    dir
}

const SCRIPT: &str = "require('@lute/process') require('@lute/system') print('loaded')";

#[test]
fn a_module_is_asked_for_until_the_answer_is_always() {
    let dir = shop(SCRIPT, Some("{}"));
    let shown = run(dir.path(), &["o\n", "a\n"]);
    assert!(
        shown.contains("at main.luau:1   require('@lute/process')"),
        "{shown}"
    );
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
    let shown = run(dir.path(), &["n\n"]);
    assert!(
        shown.contains("permission denied for module `@lute/process`"),
        "{shown}"
    );
    let shown = run(dir.path(), &["a\n"]);
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
    let shown = run(dir.path(), &[]);
    assert!(
        shown.ends_with("loaded\r\n") && !shown.contains('?'),
        "{shown}"
    );
}

#[test]
fn what_a_project_lists_is_asked_for_once_and_then_for_what_is_added() {
    let list = |names: &str| format!(r#"{{ "allow": [{names}] }}"#);
    let dir = shop(SCRIPT, Some(&list(r#""@lute/process""#)));
    let shown = run(dir.path(), &["a\n", "n\n"]);
    assert!(
        shown.contains("shop/neoc.json asks for:\r\n  @lute/process\r\n"),
        "{shown}"
    );

    let both = list(r#""@lute/process", "@lute/system""#);
    fs::write(dir.path().join("shop/neoc.json"), both).unwrap();
    let shown = run(dir.path(), &["o\n"]);
    assert!(shown.contains("asks for:\r\n  @lute/system\r\n"), "{shown}");
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
    let shown = run(dir.path(), &["a\n"]);
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
    let shown = run(dir.path(), &[]);
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

#[test]
fn an_answer_typed_before_the_question_does_not_count() {
    let script = "require('@lute/system')
        local start = os.clock()
        while os.clock() - start < 0.3 do end
        require('@lute/process') print('loaded')";
    let dir = shop(script, None);
    // Another answer, a line without its end, and more than the terminal holds, so that the rest only gets in once neoc
    // has dropped the first part.
    for typed_at_once in ["o\na\n", "o\na", &"o\n".repeat(10_000)] {
        let shown = run(dir.path(), &[typed_at_once, "n\n"]);
        // Nothing of it is shown behind the question, which could push that off the screen.
        assert!(
            shown.contains(
                "allow [a]lways > n\r\nmain.luau:4: permission denied for module `@lute/process`"
            ),
            "{shown}"
        );
    }
}

#[test]
fn the_question_shows_the_line_of_a_module_behind_a_link() {
    let dir = shop("require('./pears')", None);
    fs::write(dir.path().join("pears.luau"), "return\nrequire('@lute/fs')").unwrap();
    symlink("../pears.luau", dir.path().join("shop/pears.luau")).unwrap();
    let shown = run(dir.path(), &["n\n"]);
    assert!(
        shown.contains("at pears.luau:2   require('@lute/fs')"),
        "{shown}"
    );
}

#[test]
fn a_long_list_is_asked_about_in_parts_that_fit_on_the_screen() {
    // Some are there twice, but only asked about once.
    let names: String = (0..9)
        .chain(0..9)
        .map(|number| format!(r#", "pears{number}""#))
        .collect();
    let list = format!(r#"{{ "allow": ["@lute/process"{names}] }}"#);
    let dir = shop("require('@lute/process') print('loaded')", Some(&list));
    // A row for each path, one for each name, one for the answers, and one stays free.
    let shown = run_in("shop", dir.path(), (12, 1000), &["a\n", "n\n"]);
    let (first, second) = shown.split_once("Allow these 8 ").unwrap();
    assert!(first.contains("  pears6\r\n("), "{shown}");
    assert!(
        second.contains("asks for:\r\n  pears7\r\n  pears8\r\n("),
        "{shown}"
    );
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
    let shown = run_in("shop", dir.path(), (4, 1000), &["n\n"]);
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

#[test]
fn a_terminal_without_a_size_gets_a_question_for_each_name() {
    let dir = shop(
        SCRIPT,
        Some(r#"{ "allow": ["@lute/process", "@lute/system"] }"#),
    );
    let shown = run_in("shop", dir.path(), (0, 0), &["o\n", "o\n"]);
    assert!(
        shown.contains("Allow @lute/process for all that runs?"),
        "{shown}"
    );
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

#[test]
fn a_list_is_not_asked_about_again_where_an_answer_covers_the_rest() {
    let list = r#"{ "allow": ["@rust/std/thread", "@rust/std/arch", "@rust/std/env", "@rust/std/fs", "@rust/std/os",
        "@rust/std/panic", "@rust/std/process", "@rust/std/sync", "@rust/std"] }"#;
    let dir = shop("print('loaded')", Some(list));
    // Only the first name fits on the screen.
    let shown = run_in("shop", dir.path(), (4, 1000), &["o\n"]);
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

#[test]
fn a_question_that_does_not_fit_is_a_no() {
    let dir = shop(SCRIPT, None);
    let shown = run_in("shop", dir.path(), (2, 20), &[]);
    assert!(shown.contains("the terminal is too small"), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
}

#[test]
fn nobody_is_asked_if_the_output_could_come_later() {
    let dir = shop("print('loaded') require('@lute/process')", None);
    let neoc = env!("CARGO_BIN_EXE_neoc");
    for (redirection, asks) in [("| cat", false), ("> log", true), ("> /dev/null", true)] {
        let mut shell = Command::new("sh");
        shell.args(["-c", &format!("\"$0\" main.luau {redirection}"), neoc]);
        let shown = talk(shell, "shop", dir.path(), SCREEN, |shown, controller| {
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
    let dir = shop("require('@lute/process') print('loaded')", None);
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
    let dir = shop("require('@lute/process')", None);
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
    let shown = talk(shell, "shop", dir.path(), SCREEN, |_, _| {});
    assert_eq!(shown, "");
    let mut part = [0; 1024];
    let size = other.read(&mut part).unwrap();
    let shown = String::from_utf8_lossy(&part[..size]);
    assert!(shown.contains("permission denied"), "{shown}");
}

#[test]
fn a_script_in_another_folder_still_asks_for_its_own_project() {
    let script = "require('@rust/std').env.set_current_dir('../other')\nrequire('@lute/process')";
    let dir = shop(script, None);
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("main.luau"), "require('@lute/process')").unwrap();
    fs::write(other.join("neoc.json"), "{}").unwrap();
    let shown = run(dir.path(), &["o\n", "a\n"]);
    assert!(
        shown.contains("at main.luau:2   require('@lute/process')"),
        "{shown}"
    );
    assert_eq!(fs::read_to_string(other.join("neoc.json")).unwrap(), "{}");
    let ours = fs::read_to_string(dir.path().join("neoc.json")).unwrap();
    assert!(ours.contains("@lute/process"), "{ours}");
}

#[test]
fn a_link_to_the_list_of_another_project_is_not_accepted_with_it() {
    let dir = shop(
        "require('@lute/process')",
        Some(r#"{ "allow": ["@lute/process"] }"#),
    );
    run(dir.path(), &["a\n"]);
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    fs::copy(dir.path().join("shop/main.luau"), other.join("main.luau")).unwrap();
    symlink("../shop/neoc.json", other.join("neoc.json")).unwrap();
    let shown = run_in("other", dir.path(), SCREEN, &["n\n", "n\n"]);
    assert!(shown.contains("other/neoc.json asks for:"), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
}
