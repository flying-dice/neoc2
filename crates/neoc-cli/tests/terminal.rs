//! The questions of neoc, answered at a terminal. The features run it without one.
#![cfg(unix)]

mod example_library;
mod pseudo_terminal;

use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink},
    path::Path,
    process::Command,
};

use pseudo_terminal::{SCREEN, open_terminal};
use rustix::fs::OFlags;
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

/// A folder with the project `shop`. Its native modules `pears` and `plums` need a permission each.
fn shop(script: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    write(dir.path(), "shop/main.luau", script);
    for fruit in ["pears", "plums"] {
        example_library::write_native_module(&dir.path().join("shop").join(fruit), "pears");
    }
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

const PEARS: &str = "local _ = require('./pears/native') print('loaded')";

#[test]
fn always_is_not_asked_about_again() {
    let dir = shop(PEARS);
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

const LIST: &str = r#"{ "allow": ["pears", "plums"] }"#;
const BOTH: &str = "print(pcall(function() return require('./pears/native') end))
    print(pcall(function() return require('./plums/native') end))";

/// What neoc reads itself has a name with an `@`, and needs a permission as a module does. `nursery` is allowed.
const INPUT: &str = "print(require('./nursery').type_of_module('-').head[1].tag)";
/// For the question, and then all of the input.
const ONCE_AND_THREE: &str = "o\nreturn 3\n\x04";

#[test]
fn a_question_for_the_input_that_a_project_lists_shows_the_folder() {
    let (dir, command) = shop_with(&["nursery"], INPUT);
    let list = r#"{ "allow": ["@neoc/stdio"] }"#;
    write(dir.path(), "shop/neoc.json", list);
    let shown = answer_on(SCREEN, command, dir.path(), &[ONCE_AND_THREE]);
    let folder = dir.path().canonicalize().unwrap().join("shop");
    let folder = folder.display();
    for line in [
        "A script wants to load @neoc/stdio\r\n".to_owned(),
        format!("  always is for whatever is in {folder}, now or later, until neoc --forget\r\n"),
        "Allow @neoc/stdio? [n]o / allow [o]nce / allow [a]lways > ".to_owned(),
    ] {
        assert!(shown.contains(&line), "{line}: {shown}");
    }
    assert!(!shown.contains("permission denied"), "{shown}");
    assert!(shown.ends_with("number\r\n"), "{shown}");
}

#[test]
fn a_no_refuses_what_a_project_lists_and_once_lasts_one_run() {
    let dir = shop(BOTH);
    write(dir.path(), "shop/neoc.json", LIST);
    let shown = run(dir.path(), &["n\n", "n\n"]);
    assert_eq!(shown.matches("permission denied").count(), 2, "{shown}");
    let note = "neoc.json asks for it, but that only counts once you have accepted it";
    assert_eq!(shown.matches(note).count(), 2, "{shown}");
    for _ in 0..2 {
        let shown = run(dir.path(), &["o\n", "o\n"]);
        assert!(!shown.contains("permission denied"), "{shown}");
    }
}

#[test]
fn a_native_module_in_a_list_is_asked_for_by_itself() {
    let script = format!("{INPUT} require('./pears/native')");
    let (dir, command) = shop_with(&["nursery"], &script);
    let list = r#"{ "allow": ["pears", "@neoc/stdio", "plums"] }"#;
    write(dir.path(), "shop/neoc.json", list);
    let shown = answer_on(SCREEN, command, dir.path(), &[ONCE_AND_THREE, "n\n"]);
    // The question for a name with an `@` leaves the others out.
    assert!(shown.contains("Allow @neoc/stdio? [n]o"), "{shown}");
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
    let script = load(ONE) + "print(require('./nursery').create_vm('./child').found())";
    let dir = shop_with_packages(&[ONE, OTHER], &script);
    let child = format!(
        "local shown = {{}}
        local print = function(_, problem) table.insert(shown, problem) end
        {}{}return {{ found = function() return table.concat(shown, '\\n') end }}",
        load(ONE),
        load(OTHER)
    );
    write(dir.path(), "shop/child.luau", &child);
    let command = allow_packages(dir.path(), &["nursery"]);
    let shown = answer_on(SCREEN, command, dir.path(), &["o\n"]);
    assert_eq!(shown.matches("permission denied").count(), 1, "{shown}");
    assert!(shown.contains(&refusal_of(OTHER)), "{shown}");
}

/// What a pipe in a project gives can be anything, so an answer for the project is not for it.
#[test]
fn a_pipe_in_a_project_gets_no_answer_of_the_project() {
    let dir = shop(PEARS);
    write(dir.path(), "shop/neoc.json", "{}");
    run(dir.path(), &["a\n"]);
    let mut shell = Command::new("sh");
    let command = "mkfifo pipe.luau && { cat main.luau > pipe.luau & \"$0\" pipe.luau; }";
    shell.args(["-c", command, env!("CARGO_BIN_EXE_neoc")]);
    let shown = answer_on(SCREEN, shell, dir.path(), &["o\n"]);
    assert!(
        shown.contains("Allow pears? [n]o / allow [o]nce > "),
        "{shown}"
    );
    assert!(!shown.contains("always"), "{shown}");
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

/// Its project would be the one further out.
#[test]
fn a_folder_has_no_answers_to_forget() {
    let dir = shop(PEARS);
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
    let shown = answer_on(SCREEN, shell, dir.path(), &["a\n", "a\n"]);
    let warning = "warning: neoc could not keep this answer, so it counts for this run only";
    assert_eq!(shown.matches(warning).count(), 2, "{shown}");
    assert!(!shown.contains("permission denied"), "{shown}");
    let folder = answers_folder(dir.path());
    assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
    run(dir.path(), &["n\n", "n\n"]);
}

#[test]
fn a_project_behind_another_link_is_asked_about_again() {
    let dir = shop("");
    let dir = dir.path();
    for project in ["one", "two"] {
        write(dir, &format!("{project}/neoc.json"), "{}");
        write(dir, &format!("{project}/main.luau"), PEARS);
        example_library::write_native_module(&dir.join(project).join("pears"), "pears");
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
    let dir = shop(PEARS);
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
        shown.contains("Allow pears? [n]o / allow [o]nce > "),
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
    let dir = shop(PEARS);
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
    let dir = shop(PEARS);
    run(dir.path(), &["a\n"]);
    let child =
        "local _ = require('./pears/native') return { found = function() return 'there' end }";
    write(dir.path(), "shop/child.luau", child);
    let script = "print(require('./nursery').create_vm('./child').found())";
    write(dir.path(), "shop/main.luau", script);
    let output = allow_packages(dir.path(), &["nursery"]).output().unwrap();
    assert_eq!(output.stdout, b"there\n", "{output:?}");
}

/// What a pipe gives is another script each time.
#[test]
fn always_is_not_offered_for_a_pipe() {
    let dir = shop("");
    // From the folder `/dev/fd`, where the script is.
    let shop = dir.path().canonicalize().unwrap().join("shop");
    let pears = format!("../..{}/pears/native", shop.display());
    let script = format!("local _ = require('{pears}') print('loaded')");
    write(dir.path(), "shop/main.luau", &script);
    let mut shell = Command::new("sh");
    // The terminal stays stdin, and the script comes through a pipe at 3.
    let command = "exec 4<&0; cat main.luau | \"$0\" /dev/fd/3 3<&0 0<&4";
    shell.args(["-c", command, env!("CARGO_BIN_EXE_neoc")]);
    let shown = answer_on(SCREEN, shell, dir.path(), &["a\n", "o\n"]);
    assert!(
        shown.contains("Allow pears? [n]o / allow [o]nce > "),
        "{shown}"
    );
    assert!(!shown.contains("always"), "{shown}");
    assert!(shown.ends_with("loaded\r\n"), "{shown}");
}

#[test]
fn each_module_is_asked_for_once_per_run() {
    let line = "local _, _ = require('./pears/native'), require('./plums/native')";
    let script = "print(#{ require('./pears/native'), require('./plums/native') })";
    let dir = shop(&format!("{line}\n{script}"));
    let shown = run(dir.path(), &["o\n", "o\n"]);
    let line = format!("at ./main.luau:1   {line}\r\n");
    assert_eq!(shown.matches(&line).count(), 2, "{shown}");
    assert!(shown.ends_with("2\r\n"), "{shown}");
    // The next run knows nothing of that.
    let shown = run(dir.path(), &["n\n"]);
    assert!(
        shown.contains("permission denied for module `pears`"),
        "{shown}"
    );
}

#[test]
fn a_no_is_not_asked_about_again() {
    let dir = shop("for _ = 1, 2 do print(pcall(require, './pears/native')) end");
    let shown = run(dir.path(), &["n\n"]);
    assert_eq!(shown.matches("permission denied").count(), 2, "{shown}");
}

#[test]
fn an_answer_typed_before_the_question_does_not_count() {
    let script = "local _ = require('./plums/native')
        local start = os.clock()
        while os.clock() - start < 0.3 do end
        local _ = require('./pears/native') print('loaded')";
    let dir = shop(script);
    // Another answer, a line without its end, and more than the terminal holds, so that the rest only gets in once neoc
    // has dropped the first part.
    for typed_at_once in ["o\no\n", "o\no", &"o\n".repeat(10_000)] {
        let shown = run(dir.path(), &[typed_at_once, "n\n"]);
        // Nothing of it is shown behind the question, which could push that off the screen.
        assert!(
            shown.contains(
                "allow [a]lways > n\r\n./main.luau:4: permission denied for module `pears`"
            ),
            "{shown}"
        );
    }
}

#[test]
fn the_question_shows_the_line_of_a_module_behind_a_link() {
    let dir = shop("require('./stall')");
    let stall = "local place = './pears/native'\nreturn require(place)";
    write(dir.path(), "stall.luau", stall);
    symlink("../stall.luau", dir.path().join("shop/stall.luau")).unwrap();
    let shown = run(dir.path(), &["n\n"]);
    assert!(
        shown.contains("at ./stall.luau:2   return require(place)"),
        "{shown}"
    );
}

/// The source chooses the name of the script, whose own third line asks for nothing.
#[test]
fn a_loaded_source_does_not_pass_for_a_line_of_the_script() {
    let (dir, command) = shop_with(
        &["nursery"],
        "local neoc = require('./nursery/native').neoc
        local source = '\\n\\nlocal _ = require(\"./pears/native\")'
        print('a line of the script') neoc.load(neoc.compile(source), '@./main.luau')()",
    );
    let shown = answer_on(SCREEN, command, dir.path(), &["n\n"]);
    let place = "at ./main.luau:3, or source that a script has loaded under this name";
    assert!(shown.contains(place), "{shown}");
    assert!(!shown.contains("a line of the script')"), "{shown}");
}

/// A VM remembers the names of 1,000 sources. After that, each name may be one that a script has made up.
#[test]
fn after_very_many_loaded_sources_any_place_can_be_one() {
    let (dir, command) = shop_with(
        &["nursery"],
        "local neoc = require('./nursery/native').neoc
        for name = 1, 2000 do neoc.load(neoc.compile(''), `@{name}`) end
        local _ = require('./pears/native')",
    );
    let shown = answer_on(SCREEN, command, dir.path(), &["n\n"]);
    let place = "at ./main.luau:3, or source that a script has loaded under this name";
    assert!(shown.contains(place), "{shown}");
}

#[test]
fn a_question_that_does_not_fit_is_a_no() {
    let (dir, _) = shop_with(&["nursery"], INPUT);
    let run_on = |size, answers: &[&str]| {
        let command = neoc(dir.path(), &["--allow", "nursery", "main.luau"]);
        answer_on(size, command, dir.path(), answers)
    };
    // All but the first line: where the script asks, what `always` is for, and the last one.
    let shown = run_on((2, 1000), &[]);
    assert!(shown.contains("the terminal is too small"), "{shown}");
    assert!(!shown.contains("Allow @neoc/stdio?"), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
    let shown = run_on((3, 1000), &[ONCE_AND_THREE]);
    assert!(shown.contains("Allow @neoc/stdio?"), "{shown}");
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

/// Not the home folder, and no alias.
#[test]
fn the_question_for_a_native_module_shows_that_a_strange_folder_is_a_folder() {
    for folder in ["~", "@rust"] {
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

/// Gives the project these examples of `neoc-module` as packages, and returns the `neoc` that runs `main.luau` and loads them without a question.
fn allow_packages(dir: &Path, packages: &[&str]) -> Command {
    for package in packages {
        example_library::write_package(&dir.join("shop").join(package), package);
    }
    neoc(dir, &["--allow", &packages.join(","), "main.luau"])
}

fn shop_with(packages: &[&str], script: &str) -> (TempDir, Command) {
    let dir = shop(script);
    let command = allow_packages(dir.path(), packages);
    (dir, command)
}

#[test]
fn a_question_closes_nothing_that_a_package_has_open() {
    let (dir, command) = shop_with(
        &["sluice"],
        "local gate = require('./sluice').open()
        local _ = require('./pears/native')
        gate:write('water')
        print('written')",
    );
    let shown = answer_on(SCREEN, command, dir.path(), &["o\n"]);
    assert!(shown.contains("A script wants"), "{shown}");
    assert!(shown.ends_with("written\r\n"), "{shown}");
}

#[test]
fn nobody_is_asked_while_a_package_reads() {
    let (dir, command) = shop_with(
        &["ledger", "nursery"],
        "local ledger = require('./ledger')
        -- It counts at once, before a thread reads.
        require('./nursery').spawn(function() print(`got {ledger.read_input()}`) end)
        local _ = require('./pears/native')",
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
    let (dir, command) = shop_with(
        &["ledger"],
        "local ledger = require('./ledger')
        print('type')
        ledger.flush_output()
        print(`got {ledger.read_input()}`)
        local _ = require('./pears/native')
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
    let (dir, command) = shop_with(
        &["ledger"],
        "local ledger = require('./ledger')
        ledger.hold(60000)
        ledger.queue('queued by the library')
        local _ = require('./pears/native')",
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
    let (dir, command) = shop_with(
        &["ledger"],
        "local ledger = require('./ledger')
        -- Without the descriptor 3, a shell gives what runs behind it no input. It ends by itself, or the test would not.
        ledger.start('exec 3<&0; sleep 5 <&3 >/dev/null 2>&1 &')
        local _ = require('./pears/native')",
    );
    let shown = answer_on(SCREEN, command, dir.path(), &[]);
    assert!(!shown.contains("A script wants"), "{shown}");
    assert!(shown.contains(SHARED_INPUT), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
}

#[test]
fn a_package_that_has_shared_the_input_still_reads_it_and_nobody_is_asked() {
    let (dir, command) = shop_with(
        &["ledger"],
        "local ledger = require('./ledger')
        ledger.share_input()
        print('type')
        ledger.flush_output()
        print(`got {ledger.read_input()}`)
        local _ = require('./pears/native')",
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
    let (dir, command) = shop_with(
        &["ledger"],
        "require('./ledger').hang()
        local _ = require('./pears/native')",
    );
    let shown = answer_on(SCREEN, command, dir.path(), &[]);
    assert!(!shown.contains("A script wants"), "{shown}");
    let why = "neoc cannot ask, because a native module has not written out";
    assert!(shown.contains(why), "{shown}");
    assert!(shown.contains("permission denied"), "{shown}");
}

#[test]
fn nobody_is_asked_if_the_output_could_come_later() {
    let dir = shop("print('loaded') local _ = require('./pears/native')");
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
    let dir = shop(PEARS);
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
    let dir = shop("local _ = require('./pears/native')");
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
    let dir = shop("local _ = require('./pears/native')");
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
    let dir = shop("local _ = require('./pears/native')");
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
    let dir = shop("local _ = require('./pears/native')");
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
    let (dir, command) = shop_with(
        &["nursery"],
        "local _ = require('./plums/native')
        require('./nursery').create_vm('./child')
        print((pcall(require, './plums/native')))
        local _ = require('./pears/native')",
    );
    // This one is not asked about either.
    let child =
        "return { refused = pcall(require, './pears/native'), found = require('./plums/native') }";
    write(dir.path(), "shop/child.luau", child);
    let shown = answer_on(SCREEN, command, dir.path(), &["o\n"]);
    assert!(shown.contains("true"), "{shown}");
    assert!(
        shown.contains("main.luau:4: permission denied for module `pears`"),
        "{shown}"
    );
}

/// There was a question before it started. What is typed after that is for what the program has left behind.
#[test]
fn a_program_gets_what_is_typed_once_a_package_has_started_it() {
    let (dir, command) = shop_with(
        &["ledger"],
        "local _ = require('./plums/native')
        require('./ledger').start('exec 3<&0; (read answer; echo got $answer) <&3 &')
        print(pcall(require, './pears/native'))",
    );
    let mut typed = 0;
    let shown = talk(command, dir.path(), SCREEN, |shown, controller| {
        let shown = String::from_utf8_lossy(shown);
        let signs = ["[a]lways > ", "permission denied"];
        if signs.get(typed).is_some_and(|sign| shown.contains(sign)) {
            controller.write_all(b"o\n").unwrap();
            typed += 1;
        }
    });
    assert_eq!(shown.matches("A script wants").count(), 1, "{shown}");
    assert!(shown.contains("wants to load plums"), "{shown}");
    assert!(shown.contains("got o"), "{shown}");
}
