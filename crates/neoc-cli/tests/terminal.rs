//! The questions of neoc, answered at a terminal. The features run it without one.
#![cfg(unix)]

mod pseudo_terminal;

use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

use pseudo_terminal::{SCREEN, open_terminal};
use rustix::fs::OFlags;
use serde_json::Value;
use tempfile::TempDir;

/// Runs `neoc main.luau` in the project `shop`.
fn run(dir: &Path, answers: &[&str]) -> String {
    run_on(SCREEN, dir, answers)
}

/// The same on a screen of any size, in rows and columns.
fn run_on(size: (u16, u16), dir: &Path, answers: &[&str]) -> String {
    answer_on(size, neoc(dir, &["main.luau"]), dir, answers)
}

/// Gives these answers, one for each question.
fn answer_on(size: (u16, u16), command: Command, dir: &Path, answers: &[&str]) -> String {
    let mut answers = answers.iter();
    let shown = talk(command, dir, size, |shown, controller| {
        if shown.ends_with(b"> ") {
            let answer = answers.next().expect("there is one question too many");
            controller.write_all(answer.as_bytes()).unwrap();
        }
    });
    assert_eq!(answers.next(), None, "a question is missing");
    shown
}

/// `neoc` with these arguments.
fn neoc(dir: &Path, arguments: &[&str]) -> Command {
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(arguments);
    isolate(&mut neoc, dir);
    neoc
}

/// Runs the command in `shop`, with answers that are only for this test, and nothing allowed by who runs it.
fn isolate(command: &mut Command, dir: &Path) {
    command.current_dir(dir.join("shop"));
    command.env_remove("NEOC_ALLOW");
    for variable in ["XDG_CONFIG_HOME", "APPDATA"] {
        command.env(variable, dir.join("configuration"));
    }
}

/// [`pseudo_terminal::talk`] in `shop`.
fn talk(
    mut command: Command,
    dir: &Path,
    size: (u16, u16),
    react: impl FnMut(&[u8], &mut File),
) -> String {
    isolate(&mut command, dir);
    pseudo_terminal::talk(command, size, react).0
}

/// Without any terminal. What it prints and its errors.
fn run_without_terminal(dir: &Path, arguments: &[&str]) -> String {
    let output = neoc(dir, arguments).output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    String::from_utf8(text).unwrap()
}

/// A folder with the project `shop`.
fn shop(script: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    write(dir.path(), "shop/main.luau", script);
    dir
}

fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The folder for the answers of the only project that has any.
fn answers_folder(dir: &Path) -> std::path::PathBuf {
    let folders = fs::read_dir(dir.join("configuration/neoc/permissions")).unwrap();
    let folders: Vec<_> = folders.map(|folder| folder.unwrap().path()).collect();
    assert_eq!(folders.len(), 1);
    folders[0].clone()
}

const PROCESS: &str = "require('@lute/process') print('loaded')";

#[test]
fn always_is_not_asked_about_again() {
    let dir = shop(PROCESS);
    let dir = dir.path();
    let shown = run(dir, &["a\n"]);
    let script = dir.canonicalize().unwrap().join("shop/main.luau");
    let line = format!(
        "  always is for whatever is at {}, now or later, until neoc --forget\r\n",
        script.display()
    );
    assert!(shown.contains(&line), "{shown}");
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
    let shown = run(dir, &[]);
    assert_eq!(shown, "loaded\r\n");
    for arguments in [&["main.luau"][..], &["--no-prompt", "main.luau"]] {
        assert_eq!(run_without_terminal(dir, arguments), "loaded\n");
    }
    let shown = answer_on(SCREEN, neoc(dir, &["--no-prompt", "main.luau"]), dir, &[]);
    assert_eq!(shown, "loaded\r\n");
}

const LIST: &str = r#"{ "allow": ["@lute/process", "@lute/system"] }"#;
const BOTH: &str = "print(pcall(require, '@lute/process')) print(pcall(require, '@lute/system'))";

#[test]
fn a_question_about_a_list_shows_all_of_it_and_the_folder() {
    let dir = shop(BOTH);
    write(dir.path(), "shop/neoc.json", LIST);
    let shown = run(dir.path(), &["o\n"]);
    let folder = dir.path().canonicalize().unwrap().join("shop");
    let folder = folder.display();
    for line in [
        "A script wants to load @lute/process\r\n".to_owned(),
        format!("  {folder}/neoc.json asks for: @lute/process, @lute/system\r\n"),
        format!("  always is for whatever is in {folder}, now or later, until neoc --forget\r\n"),
        "Allow these 2? [n]o / allow [o]nce / allow [a]lways > ".to_owned(),
    ] {
        assert!(shown.contains(&line), "{line}: {shown}");
    }
    assert!(!shown.contains("permission denied"), "{shown}");
}

#[test]
fn a_no_refuses_all_of_a_list_and_once_lasts_one_run() {
    let dir = shop(BOTH);
    write(dir.path(), "shop/neoc.json", LIST);
    let shown = run(dir.path(), &["n\n"]);
    assert_eq!(shown.matches("permission denied").count(), 2, "{shown}");
    let note = "neoc.json asks for it, but that only counts once you have accepted it";
    assert_eq!(shown.matches(note).count(), 2, "{shown}");
    for _ in 0..2 {
        let shown = run(dir.path(), &["o\n"]);
        assert!(!shown.contains("permission denied"), "{shown}");
    }
}

#[test]
fn a_native_module_in_a_list_is_asked_for_by_itself() {
    let dir = shop("require('@lute/process') require('./pears/native')");
    native_module(&dir.path().join("shop/pears"));
    let list = r#"{ "allow": ["pears", "@lute/process", "@lute/time"] }"#;
    write(dir.path(), "shop/neoc.json", list);
    let shown = run(dir.path(), &["o\n", "n\n"]);
    // The one question for names with an `@` leaves it out, and it has none for `@lute/time`, which needs no permission.
    assert!(shown.contains("Allow @lute/process? [n]o"), "{shown}");
    assert!(!shown.contains("asks for:"), "{shown}");
    assert!(shown.contains("  from pears/native.luau\r\n"), "{shown}");
    assert!(shown.contains("Allow pears? [n]o"), "{shown}");
}

/// Two packages with the name `pears` from elsewhere, so with one place but two sources.
const ONE: &str = "other/pears/pears@0123456789abcdef";
const OTHER: &str = "other/pears/pears@fedcba9876543210";

/// The file with the types of the module `pears` in this package, as neoc shows it.
fn types_in(package: &str) -> String {
    format!("neoc_packages/{package}/pears/native.luau")
}

/// Loads that module and prints why it could not. The libraries are empty, so it cannot even if it is allowed.
fn load(package: &str) -> String {
    let module = types_in(package);
    let module = module.trim_end_matches(".luau");
    format!("print(pcall(require, './{module}'))\n")
}

fn refusal_of(package: &str) -> String {
    let from = types_in(package);
    format!("permission denied for module `pears` from {from}")
}

/// A project with a native module `pears` in each of these packages.
fn shop_with_packages(packages: &[&str], script: &str) -> TempDir {
    let dir = shop(script);
    for package in packages {
        let folder = dir.path().join("shop").join(types_in(package));
        native_module(folder.parent().unwrap());
    }
    dir
}

/// Whether the answer `always` for the module in `first` counts for the one in `second`.
fn keeps_for(first: &str, second: &str) -> bool {
    let dir = shop_with_packages(&[first, second], &load(first));
    let shown = run(dir.path(), &["a\n"]);
    assert!(!shown.contains("permission denied"), "{shown}");
    write(dir.path(), "shop/main.luau", &load(second));
    let shown = run_without_terminal(dir.path(), &["main.luau"]);
    !shown.contains("permission denied for module `pears`")
}

#[test]
fn an_answer_for_a_native_module_is_for_its_source() {
    let release = "github.com/example/pears@v1.2.0";
    assert!(keeps_for(release, "github.com/example/pears@v1.3.0"));
    assert!(!keeps_for(release, "github.com/other/pears@v1.2.0"));
    assert!(keeps_for(ONE, ONE));
    assert!(!keeps_for(ONE, OTHER));
}

/// Both have the name and the place of one module, but only one was accepted. The other one is refused, and takes nothing
/// from that answer.
#[test]
fn an_answer_for_one_source_does_not_load_another_with_its_name() {
    let dir = shop_with_packages(&[ONE, OTHER], &load(ONE));
    run(dir.path(), &["a\n"]);
    for script in [load(OTHER) + &load(ONE), load(ONE) + &load(OTHER)] {
        write(dir.path(), "shop/main.luau", &script);
        let shown = run_without_terminal(dir.path(), &["main.luau"]);
        assert_eq!(shown.matches("permission denied").count(), 1, "{shown}");
        assert!(shown.contains(&refusal_of(OTHER)), "{shown}");
    }
}

/// Loads one, the other and the first one again, with this answer for the first and `no` for the other.
fn accept_only_the_first(dir: &Path, answer: &str) -> String {
    let script = load(ONE) + &load(OTHER) + &load(ONE);
    write(dir, "shop/main.luau", &script);
    let shown = run(dir, &[answer, "n\n"]);
    for package in [ONE, OTHER] {
        let from = format!("  from {}\r\n", types_in(package));
        assert_eq!(shown.matches(&from).count(), 1, "{shown}");
    }
    assert_eq!(shown.matches("permission denied").count(), 1, "{shown}");
    assert!(shown.contains(&refusal_of(OTHER)), "{shown}");
    shown
}

#[test]
fn a_yes_in_this_run_is_for_one_source() {
    for answer in ["a\n", "o\n"] {
        let dir = shop_with_packages(&[ONE, OTHER], "");
        accept_only_the_first(dir.path(), answer);
    }
}

#[test]
fn a_yes_that_cannot_be_kept_is_for_one_source_too() {
    let dir = shop_with_packages(&[ONE, OTHER], "");
    write(dir.path(), "configuration", "");
    let shown = accept_only_the_first(dir.path(), "a\n");
    assert!(shown.contains("neoc could not keep this answer"), "{shown}");
}

#[test]
fn each_source_can_be_accepted_in_one_run() {
    let dir = shop_with_packages(&[ONE, OTHER], &(load(ONE) + &load(OTHER)));
    run(dir.path(), &["a\n", "a\n"]);
    let shown = run_without_terminal(dir.path(), &["main.luau"]);
    assert!(!shown.contains("permission denied"), "{shown}");
}

#[test]
fn a_name_that_is_allowed_from_the_start_is_for_every_source() {
    let dir = shop_with_packages(&[ONE, OTHER], &(load(ONE) + &load(OTHER)));
    for command in [
        "\"$0\" --allow pears main.luau",
        "NEOC_ALLOW=pears \"$0\" main.luau",
    ] {
        // In a shell, because `talk` removes `NEOC_ALLOW` from the command that it gets.
        let mut shell = Command::new("sh");
        shell.args(["-c", command, env!("CARGO_BIN_EXE_neoc")]);
        let shown = answer_on(SCREEN, shell, dir.path(), &[]);
        assert!(!shown.contains("permission denied"), "{shown}");
    }
}

#[test]
fn releases_of_one_repository_are_asked_for_once() {
    let releases = [
        "github.com/example/pears@v1.2.0",
        "github.com/example/pears@v1.3.0",
    ];
    let script = releases.map(load).concat();
    let dir = shop_with_packages(&releases, &script);
    let shown = run(dir.path(), &["o\n"]);
    assert!(!shown.contains("permission denied"), "{shown}");
}

/// Else a script that can write files could make new packages until it gets a yes.
#[test]
fn a_no_for_one_source_is_for_the_name() {
    let dir = shop_with_packages(&[ONE, OTHER], &(load(ONE) + &load(OTHER)));
    let shown = run(dir.path(), &["n\n"]);
    assert!(shown.contains(&refusal_of(ONE)), "{shown}");
    assert!(shown.contains(&refusal_of(OTHER)), "{shown}");
}

#[test]
fn another_vm_gets_only_the_accepted_source() {
    let script = load(ONE) + "print(require('@lute/vm').create('./child').found())";
    let dir = shop_with_packages(&[ONE, OTHER], &script);
    let child = format!(
        "local shown = {{}}
        local print = function(_, problem) table.insert(shown, problem) end
        {}{}return {{ found = function() return table.concat(shown, '\\n') end }}",
        load(ONE),
        load(OTHER)
    );
    write(dir.path(), "shop/child.luau", &child);
    let shown = run(dir.path(), &["o\n"]);
    assert_eq!(shown.matches("permission denied").count(), 1, "{shown}");
    assert!(shown.contains(&refusal_of(OTHER)), "{shown}");
}

/// What a pipe in a project gives can be anything, so an answer for the project is not for it.
#[test]
fn a_pipe_in_a_project_gets_no_answer_of_the_project() {
    let dir = shop(PROCESS);
    write(dir.path(), "shop/neoc.json", "{}");
    run(dir.path(), &["a\n"]);
    let mut shell = Command::new("sh");
    let command = "mkfifo pipe.luau && { cat main.luau > pipe.luau & \"$0\" pipe.luau; }";
    shell.args(["-c", command, env!("CARGO_BIN_EXE_neoc")]);
    let shown = answer_on(SCREEN, shell, dir.path(), &["o\n"]);
    assert!(
        shown.contains("Allow @lute/process? [n]o / allow [o]nce > "),
        "{shown}"
    );
    assert!(!shown.contains("always"), "{shown}");
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

/// Its project would be the one further out.
#[test]
fn a_folder_has_no_answers_to_forget() {
    let dir = shop(PROCESS);
    write(dir.path(), "shop/neoc.json", "{}");
    write(dir.path(), "shop/inner/neoc.json", "{}");
    run(dir.path(), &["a\n"]);
    let output = neoc(dir.path(), &["--forget", "inner"]).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("inner: it is no file"), "{error}");
    assert_eq!(run_without_terminal(dir.path(), &["main.luau"]), "loaded\n");
}

/// Else a later run would count what neoc has said is only for this one.
#[test]
fn nothing_is_left_of_an_answer_that_cannot_be_written() {
    let dir = shop(BOTH);
    write(dir.path(), "shop/neoc.json", LIST);
    let mut shell = Command::new("sh");
    // Files can be made, but nothing can be written into them.
    let command = "trap '' XFSZ; ulimit -f 0; exec \"$0\" main.luau";
    shell.args(["-c", command, env!("CARGO_BIN_EXE_neoc")]);
    let shown = answer_on(SCREEN, shell, dir.path(), &["a\n"]);
    assert!(
        shown.contains("warning: neoc could not keep this answer, so it counts for this run only"),
        "{shown}"
    );
    assert!(!shown.contains("permission denied"), "{shown}");
    let folder = answers_folder(dir.path());
    assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
    run(dir.path(), &["n\n"]);
}

#[test]
fn a_project_behind_another_link_is_asked_about_again() {
    let dir = shop("");
    let dir = dir.path();
    for project in ["one", "two"] {
        write(dir, &format!("{project}/neoc.json"), "{}");
        write(dir, &format!("{project}/main.luau"), PROCESS);
    }
    let [link, other_link] = ["link", "other_link"].map(|name| dir.join("shop").join(name));
    for link in [&link, &other_link] {
        symlink("../one", link).unwrap();
    }
    let ask =
        |script: &str, answers: &[&str]| answer_on(SCREEN, neoc(dir, &[script]), dir, answers);
    ask("link/main.luau", &["a\n"]);
    ask("link/main.luau", &[]);
    ask("other_link/main.luau", &["n\n"]);
    ask("../one/main.luau", &["n\n"]);
    fs::remove_file(&link).unwrap();
    symlink("../two", &link).unwrap();
    ask("link/main.luau", &["n\n"]);
}

#[test]
fn without_a_terminal_nothing_listed_is_allowed() {
    let dir = shop(BOTH);
    write(dir.path(), "shop/neoc.json", LIST);
    let shown = run_without_terminal(dir.path(), &["main.luau"]);
    assert_eq!(shown.matches("permission denied").count(), 2, "{shown}");
    assert_eq!(shown.matches("neoc.json asks for it").count(), 2, "{shown}");
}

#[test]
fn answers_that_others_can_change_do_not_count() {
    let dir = shop(PROCESS);
    run(dir.path(), &["a\n"]);
    let folder = answers_folder(dir.path());
    for (path, expected) in [(&folder, 0o700), (&file_in(&folder), 0o600)] {
        let mode = fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, expected);
    }
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o720)).unwrap();
    let shown = run(dir.path(), &["o\n"]);
    assert!(shown.contains("warning: "), "{shown}");
    assert!(shown.contains("No earlier answer counts"), "{shown}");
    assert!(
        shown.contains("Allow @lute/process? [n]o / allow [o]nce > "),
        "{shown}"
    );
    // To forget them still works.
    let shown = run_without_terminal(dir.path(), &["--forget", "main.luau"]);
    assert!(
        shown.starts_with("forgot what was always allowed for "),
        "{shown}"
    );
    assert!(!folder.exists());
}

fn file_in(folder: &Path) -> std::path::PathBuf {
    fs::read_dir(folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
}

#[test]
fn an_answer_that_cannot_be_kept_counts_for_the_run() {
    let dir = shop(PROCESS);
    write(dir.path(), "configuration", "");
    for _ in 0..2 {
        let shown = run(dir.path(), &["a\n"]);
        assert!(
            shown.contains(
                "warning: neoc could not keep this answer, so it counts for this run only"
            ),
            "{shown}"
        );
        assert!(shown.ends_with("loaded\r\n"), "{shown}");
    }
}

#[test]
fn a_kept_answer_counts_in_another_vm() {
    let dir = shop(PROCESS);
    run(dir.path(), &["a\n"]);
    let child = "require('@lute/process') return { found = function() return 'there' end }";
    write(dir.path(), "shop/child.luau", child);
    let script = "print(require('@lute/vm').create('./child').found())";
    write(dir.path(), "shop/main.luau", script);
    assert_eq!(run_without_terminal(dir.path(), &["main.luau"]), "there\n");
}

/// What a pipe gives is another script each time.
#[test]
fn always_is_not_offered_for_a_pipe() {
    let dir = shop(PROCESS);
    let mut shell = Command::new("sh");
    // The terminal stays stdin, and the script comes through a pipe at 3.
    let command = "exec 4<&0; cat main.luau | \"$0\" /dev/fd/3 3<&0 0<&4";
    shell.args(["-c", command, env!("CARGO_BIN_EXE_neoc")]);
    let shown = answer_on(SCREEN, shell, dir.path(), &["a\n", "o\n"]);
    assert!(
        shown.contains("Allow @lute/process? [n]o / allow [o]nce > "),
        "{shown}"
    );
    assert!(!shown.contains("always"), "{shown}");
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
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
                "allow [a]lways > n\r\n./main.luau:4: permission denied for module `@lute/process`"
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
    // All but the first line: where the script asks, what `always` is for, and the last one.
    let shown = run_on((2, 1000), dir.path(), &[]);
    assert!(shown.contains("the terminal is too small"), "{shown}");
    assert!(!shown.contains("Allow @lute/fs?"), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
    let shown = run_on((3, 1000), dir.path(), &["o\n"]);
    assert!(shown.contains("Allow @lute/fs?"), "{shown}");
    assert!(!shown.contains("permission denied"), "{shown}");
}

#[test]
fn the_question_for_a_native_module_shows_where_it_is_from() {
    let dir = shop("require('./pears/native')");
    native_module(&dir.path().join("shop/pears"));
    let shown = run(dir.path(), &["n\n"]);
    assert!(shown.contains("  from pears/native.luau\r\n"), "{shown}");
    // All but its first line, and one less.
    let shown = run_on((4, 1000), dir.path(), &["n\n"]);
    assert!(shown.contains("Allow pears?"), "{shown}");
    let shown = run_on((3, 1000), dir.path(), &[]);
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

/// Builds the example `ledger` of `neoc-module` and returns where Cargo says that it is, which depends on its settings.
fn ledger() -> &'static Path {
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

/// A project that has the example `ledger` as a package, which `neoc --allow ledger` loads without a question.
fn shop_with_ledger(script: &str) -> (TempDir, Command) {
    let dir = shop(script);
    let package = dir.path().join("shop/ledger");
    fs::create_dir(&package).unwrap();
    let init = include_str!("../../neoc-module/examples/ledger.luau");
    fs::write(package.join("init.luau"), init).unwrap();
    let types = include_str!("../../neoc-module/examples/ledger-native.luau");
    fs::write(package.join("native.luau"), types).unwrap();
    fs::copy(ledger(), package.join(neoc_module::files::library())).unwrap();
    let command = neoc(dir.path(), &["--allow", "ledger", "main.luau"]);
    (dir, command)
}

#[test]
fn nobody_is_asked_while_a_package_reads() {
    let (dir, command) = shop_with_ledger(
        "local task = require('@lute/task')
        local ledger = require('./ledger')
        -- It counts at once, before a thread reads.
        task.spawn(function() print(`got {ledger.read_input()}`) end)
        require('@lute/process')",
    );
    let mut has_typed = false;
    let shown = talk(command, dir.path(), SCREEN, |shown, controller| {
        let is_denied = String::from_utf8_lossy(shown).contains("permission denied");
        if is_denied && !has_typed {
            controller.write_all(b"pears\n").unwrap();
            has_typed = true;
        }
    });
    assert!(!shown.contains("A script wants"), "{shown}");
    assert!(
        shown.contains("neoc cannot ask while the script reads what is typed"),
        "{shown}"
    );
    assert!(shown.contains("got pears"), "{shown}");
}

#[test]
fn a_question_is_asked_once_a_package_has_read() {
    let (dir, command) = shop_with_ledger(
        "local ledger = require('./ledger')
        print('type')
        ledger.flush_output()
        print(`got {ledger.read_input()}`)
        require('@lute/process')
        print('loaded')",
    );
    let mut typed = 0;
    let shown = talk(command, dir.path(), SCREEN, |shown, controller| {
        let (sign, answer): (&[u8], &[u8]) = match typed {
            0 => (b"type\r\n", b"pears\n"),
            1 => (b"> ", b"o\n"),
            _ => return,
        };
        if shown.ends_with(sign) {
            controller.write_all(answer).unwrap();
            typed += 1;
        }
    });
    assert!(shown.contains("got pears"), "{shown}");
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

#[test]
fn what_a_library_has_on_the_way_comes_before_a_question() {
    let (dir, command) = shop_with_ledger(
        "local ledger = require('./ledger')
        ledger.hold(60000)
        ledger.queue('queued by the library')
        require('@lute/process')",
    );
    let shown = answer_on(SCREEN, command, dir.path(), &["n\n"]);
    let queued = shown.find("queued by the library").expect(&shown);
    let question = shown.find("A script wants").expect(&shown);
    assert!(queued < question, "{shown}");
}

const SHARED_INPUT: &str =
    "neoc cannot ask, because a program that the script has started could read the answer";

/// The program has ended, and what it has left behind still has the terminal.
#[test]
fn nobody_is_asked_once_a_package_has_started_a_program() {
    let (dir, command) = shop_with_ledger(
        "local ledger = require('./ledger')
        -- Without the descriptor 3, a shell gives what runs behind it no input. It ends by itself, or the test would not.
        ledger.start('exec 3<&0; sleep 5 <&3 >/dev/null 2>&1 &')
        require('@lute/process')",
    );
    let shown = answer_on(SCREEN, command, dir.path(), &[]);
    assert!(!shown.contains("A script wants"), "{shown}");
    assert!(shown.contains(SHARED_INPUT), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
}

#[test]
fn a_package_that_has_shared_the_input_still_reads_it_and_nobody_is_asked() {
    let (dir, command) = shop_with_ledger(
        "local ledger = require('./ledger')
        ledger.share_input()
        print('type')
        ledger.flush_output()
        print(`got {ledger.read_input()}`)
        require('@lute/process')",
    );
    let mut has_typed = false;
    let shown = talk(command, dir.path(), SCREEN, |shown, controller| {
        if !has_typed && shown.ends_with(b"type\r\n") {
            controller.write_all(b"pears\n").unwrap();
            has_typed = true;
        } else if shown.ends_with(b"> ") {
            // So that a question, which would be wrong, does not wait for ever.
            controller.write_all(b"n\n").unwrap();
        }
    });
    assert!(shown.contains("got pears"), "{shown}");
    assert!(!shown.contains("A script wants"), "{shown}");
    assert!(shown.contains(SHARED_INPUT), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
}

/// What it may still write could change what the question seems to say.
#[test]
fn nobody_is_asked_while_a_library_does_not_write_out() {
    let (dir, command) = shop_with_ledger(
        "require('./ledger').hang()
        require('@lute/process')",
    );
    let shown = answer_on(SCREEN, command, dir.path(), &[]);
    assert!(!shown.contains("A script wants"), "{shown}");
    let why = "neoc cannot ask, because a native module has not written out";
    assert!(shown.contains(why), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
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
        let signs = ["[a]lways > ", "permission denied"];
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
    let mut neoc = neoc(dir.path(), &["-A", "main.luau"]);
    let neoc = neoc.stdout(terminal).stderr(Stdio::piped());
    let mut child = neoc.spawn().unwrap();
    // It holds the terminal open.
    neoc.stdout(Stdio::null());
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
