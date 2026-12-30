//! Runs `requirements/features` against real programs, from outside.
//!
//! The programs are always release builds, because the spec has time limits.

#[cfg(unix)]
mod pseudo_terminal;

use std::{
    env::{
        self,
        consts::{DLL_PREFIX, DLL_SUFFIX},
    },
    ffi::OsStr,
    fs,
    io::Write,
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use cucumber::{World as _, cli, gherkin::Step, given, then, when, writer::Stats as _};
use tempfile::TempDir;

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../requirements/features");
/// `target`, where cargo puts its `tmp`.
const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");
const MOST_TIMED_RUNS: usize = 100;
/// No run starts after that, so that a program that has become very slow does not hold up all tests.
const TIME_FOR_TIMED_RUNS: Duration = Duration::from_secs(20);

#[derive(Debug, cucumber::World)]
#[world(init = Self::new)]
struct World {
    dir: TempDir,
    /// Where neoc keeps the answers of this scenario.
    configuration: TempDir,
    /// Which functions the example `program` gives its scripts.
    functions: &'static str,
    /// Environment variables for the next program.
    variables: Vec<(String, String)>,
    /// Flags of the example that limit its scripts.
    limits: Vec<String>,
    command: Command,
    output: Option<Output>,
}

impl World {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
            configuration: TempDir::new().unwrap(),
            functions: "low-level",
            variables: Vec::new(),
            limits: Vec::new(),
            command: Command::new(""),
            output: None,
        }
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Copies the library that an example of `neoc-module` is. `to` has no suffix.
    fn copy_library(&self, example: &str, to: &str) {
        let name = format!("release/examples/{DLL_PREFIX}{example}{DLL_SUFFIX}");
        let to = self.dir.path().join(format!("{to}{DLL_SUFFIX}"));
        fs::copy(Path::new(TARGET).join(name), to).unwrap();
    }

    fn run(&mut self, program: &str, arguments: &[impl AsRef<OsStr>]) {
        let folder = self.dir.path().to_path_buf();
        self.run_in(&folder, program, arguments);
    }

    fn run_in(&mut self, folder: &Path, program: &str, arguments: &[impl AsRef<OsStr>]) {
        let program = Path::new(TARGET).join("release").join(program);
        self.command = Command::new(program.with_extension(env::consts::EXE_EXTENSION));
        self.command.args(arguments).current_dir(folder);
        self.isolate_command();
        self.command.envs(self.variables.drain(..));
        self.output = Some(self.command.output().unwrap());
    }

    /// What the one who runs the tests has allowed does not count.
    fn isolate_command(&mut self) {
        self.command.env_remove("NEOC_ALLOW");
        for variable in ["XDG_CONFIG_HOME", "APPDATA"] {
            self.command.env(variable, self.configuration.path());
        }
    }

    fn run_scripts(&mut self, files: &[&str]) {
        let mut arguments = self.limits.clone();
        arguments.push(self.functions.into());
        arguments.extend(files.iter().map(|file| file.to_string()));
        self.run("examples/program", &arguments);
    }

    fn output(&self) -> &Output {
        self.output.as_ref().expect("nothing was run")
    }

    /// What it printed, without the last line ending.
    fn stdout(&self) -> String {
        normalized_output(&String::from_utf8(self.output().stdout.clone()).unwrap())
    }

    fn stderr(&self) -> String {
        String::from_utf8(self.output().stderr.clone()).unwrap()
    }
}

/// With the line endings of Unix, also on Windows, and without the last one.
fn normalized_output(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    text.strip_suffix('\n').unwrap_or(&text).to_owned()
}

#[given(regex = "^a file `(.+)` containing:$")]
fn a_file(world: &mut World, file: String, step: &Step) {
    world.write(&file, text_of(step));
}

#[given(regex = "^the environment variable `(.+)` is \"(.*)\"$")]
fn an_environment_variable(world: &mut World, name: String, value: String) {
    world.variables.push((name, value));
}

fn text_of(step: &Step) -> &str {
    let text = step.docstring().expect("the step has no text");
    // The parser keeps the line ending after the opening quotes.
    let text = text.strip_prefix("\r\n").or(text.strip_prefix('\n'));
    text.unwrap()
}

#[given(regex = "^a file `(.+)` with ([0-9]+) functions inside each other$")]
fn a_nested_file(world: &mut World, file: String, depth: usize) {
    let text = "local function f() ".repeat(depth) + &"end ".repeat(depth);
    world.write(&file, &text);
}

#[given(regex = "^a file `(.+)` with ([0-9]+) functions one after another$")]
fn a_long_file(world: &mut World, file: String, count: usize) {
    let function = |n| {
        format!(
            "function all.f{n}(a, b)\n    local t = {{ x = a }}\n    for i = 1, 3 do t.x += i * b end\n    return t.x\nend\n"
        )
    };
    let text: String = (0..count).map(function).collect();
    world.write(&file, &format!("local all = {{}}\n{text}"));
}

/// The example `pears` of `neoc-module` has these functions.
#[given(regex = "^the folder `(.+)` has the native module(?: with these functions:)?$")]
fn a_native_module(world: &mut World, folder: String) {
    world.write(&format!("{folder}/native.luau"), "return nil");
    world.copy_library("pears", &format!("{folder}/native"));
}

/// The example `pears` of `neoc-module` has them too.
#[given("these functions of the module can take long:")]
fn functions_on_threads(_: &mut World) {}

#[given(
    regex = "^the folder `(.+)` has the example `(.+)`, (?:whose `find` searches a folder on several threads|with this function:|with this type and these functions:)$"
)]
fn an_example_module(world: &mut World, folder: String, example: String) {
    world.write(&format!("{folder}/native.luau"), "return nil");
    world.copy_library(&example, &format!("{folder}/native"));
}

/// With the Luau files that are beside the example.
#[given(
    regex = "^the folder `(.+)` has the example `(oven|hive|nursery|ledger|sluice)` as a package, with this in it:$"
)]
fn an_example_package(world: &mut World, folder: String, example: String) {
    let [init, native] = match example.as_str() {
        "oven" => [
            include_str!("../../neoc-module/examples/oven.luau"),
            include_str!("../../neoc-module/examples/oven-native.luau"),
        ],
        "hive" => [
            include_str!("../../neoc-module/examples/hive.luau"),
            include_str!("../../neoc-module/examples/hive-native.luau"),
        ],
        "ledger" => [
            include_str!("../../neoc-module/examples/ledger.luau"),
            include_str!("../../neoc-module/examples/ledger-native.luau"),
        ],
        "sluice" => [
            include_str!("../../neoc-module/examples/sluice.luau"),
            include_str!("../../neoc-module/examples/sluice-native.luau"),
        ],
        _ => [
            include_str!("../../neoc-module/examples/nursery.luau"),
            include_str!("../../neoc-module/examples/nursery-native.luau"),
        ],
    };
    world.write(&format!("{folder}/init.luau"), init);
    world.write(&format!("{folder}/native.luau"), native);
    world.copy_library(&example, &format!("{folder}/native"));
}

#[given(regex = "^the library `(.+)` is (for another system|damaged|a folder|not made for neoc)$")]
fn an_unusable_library(world: &mut World, library: String, what: String) {
    match what.as_str() {
        "for another system" => {
            let other = if DLL_SUFFIX == ".so" { ".dll" } else { ".so" };
            world.write(&format!("{library}{other}"), "");
        }
        "damaged" => world.write(&format!("{library}{DLL_SUFFIX}"), "pears"),
        "a folder" => world.write(&format!("{library}{DLL_SUFFIX}/pears"), ""),
        _ => world.copy_library("no_module", &library),
    }
}

/// The example `program` of `luau-vm` has these functions.
#[given("a Rust function `add` that adds two numbers")]
#[given("a Rust function `size` that counts the bytes of a text")]
#[given("a Rust function `fail` that raises the error \"not today\"")]
#[given("a Rust function `broken` that panics with \"a bug\"")]
fn a_low_level_function(_: &mut World) {}

/// The example has these too. Both sets have a `broken`, so each run picks one set.
#[given(
    regex = "^the Rust function `(?:async fn fetch|fn (?:copies|load|broken|opposite|reversed|words|joined|largest|smallest|half|last_position|basket|put|count|first|pour|same|sell))\\(.*$"
)]
fn a_typed_function(world: &mut World) {
    world.functions = "typed";
}

#[given("the Rust type `Basket`, which holds the names of fruits")]
fn a_type(_: &mut World) {}

#[given(
    "`load(\"pears\")` fails with the code \"not_found\" and the message \"there are no pears\""
)]
fn load_fails(_: &mut World) {}

#[given(regex = "^a time limit of ([0-9]+) ms$")]
fn a_time_limit(world: &mut World, limit: String) {
    world.limits.extend(["--time".into(), limit]);
}

#[given(regex = "^a time limit of ([0-9]+) ms for each request$")]
fn a_time_limit_for_requests(world: &mut World, limit: String) {
    world.limits.extend(["--request".into(), limit]);
}

#[given(regex = "^a memory limit of ([0-9]+) MiB$")]
fn a_memory_limit(world: &mut World, limit: String) {
    world.limits.extend(["--memory".into(), limit]);
}

/// It runs when the same VM runs the next one.
#[given(regex = "^a script that ran `(.+)`$")]
fn a_script_that_ran(world: &mut World, script: String) {
    world.write("first.luau", &script);
}

#[given(regex = "^a script that ran `(.+)` and ended with \"(.+)\"$")]
fn a_script_that_ended(world: &mut World, script: String, error: String) {
    a_script_that_ran(world, script);
    world.run_scripts(&["first.luau"]);
    stderr_contains(world, error);
}

#[when(regex = "^I run `neoc ?([^`]*)`$")]
fn run_neoc(world: &mut World, arguments: String) {
    run_neoc_in(world, arguments, String::new());
}

#[when(regex = "^I run `neoc ([^`]+)` in the folder `([^`]+)`$")]
fn run_neoc_in(world: &mut World, arguments: String, folder: String) {
    let folder = world.dir.path().join(folder);
    // What is in quotes is one argument, so every second part stays whole.
    let mut all = Vec::new();
    for (place, part) in arguments.split('"').enumerate() {
        if place % 2 == 0 {
            all.extend(part.split_whitespace());
        } else {
            all.push(part);
        }
    }
    world.run_in(&folder, "neoc", &all);
}

#[cfg(unix)]
#[given(regex = "^I answered `always` at a terminal when I ran `neoc ([^`]+)`$")]
fn answered_always(world: &mut World, arguments: String) {
    use std::io::Write;

    prepare_neoc(world, &arguments);
    let command = std::mem::replace(&mut world.command, Command::new(""));
    let mut questions = 0;
    let screen = pseudo_terminal::SCREEN;
    let (shown, status) = pseudo_terminal::talk(command, screen, |shown, controller| {
        if shown.ends_with(b"> ") {
            questions += 1;
            controller.write_all(b"a\n").unwrap();
        }
    });
    assert_eq!(questions, 1, "{shown}");
    assert!(
        status.success() && !shown.contains("permission denied"),
        "{shown}"
    );
}

#[when(
    "I run `neoc --allow @lute/process main.luau` with an argument that is not UTF-8, and then `pears`"
)]
fn run_neoc_with_an_odd_argument(world: &mut World) {
    #[cfg(unix)]
    let odd: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![b'a', 0xff]);
    #[cfg(windows)]
    let odd: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xd800]);
    let folder = world.dir.path().to_path_buf();
    let [allow, module, script, pears] =
        ["--allow", "@lute/process", "main.luau", "pears"].map(OsStr::new);
    let arguments = [allow, module, script, &odd, pears];
    world.run_in(&folder, "neoc", &arguments);
}

/// Only Unix lets a folder go while a program is in it. Elsewhere this only runs the script by its full
/// path.
#[when(
    regex = "^I run `neoc` with the (full|relative) path of `main.luau` in a folder that was deleted$"
)]
fn run_neoc_in_a_deleted_folder(world: &mut World, kind: String) {
    let full = world.dir.path().join("main.luau");
    if cfg!(not(unix)) {
        world.run("neoc", &[full.to_str().unwrap()]);
        return;
    }
    let relative = Path::new("../main.luau").to_owned();
    let script = if kind == "relative" { relative } else { full };
    let neoc = Path::new(TARGET).join("release/neoc").canonicalize();
    let command = r#"mkdir gone && cd gone && rmdir ../gone && "$0" "$1""#;
    world.command = Command::new("sh");
    world
        .command
        .args(["-c", command])
        .args([neoc.unwrap(), script]);
    world.command.current_dir(world.dir.path());
    world.isolate_command();
    world.output = Some(world.command.output().unwrap());
}

/// How long a program has to end that nothing keeps from ending.
const TIME_TO_END: Duration = Duration::from_secs(10);

#[when(regex = "^I run `neoc ([^`]+)` while stdin stays open and says nothing$")]
fn run_neoc_with_a_silent_stdin(world: &mut World, arguments: String) {
    let mut neoc = start_neoc(world, &arguments);
    // Held until the program has ended, so that reading it would wait.
    let stdin = neoc.stdin.take();
    world.output = Some(output_in_time(neoc));
    drop(stdin);
}

#[when(regex = "^I run `neoc ([^`]+)` with this input:$")]
fn run_neoc_with_input(world: &mut World, arguments: String, step: &Step) {
    let mut neoc = start_neoc(world, &arguments);
    let mut stdin = neoc.stdin.take().unwrap();
    stdin.write_all(text_of(step).as_bytes()).unwrap();
    drop(stdin);
    world.output = Some(output_in_time(neoc));
}

/// Makes it the command of the scenario, and does not start it.
fn prepare_neoc(world: &mut World, arguments: &str) {
    let program = Path::new(TARGET).join("release/neoc");
    world.command = Command::new(program.with_extension(env::consts::EXE_EXTENSION));
    world.command.args(arguments.split_whitespace());
    world.command.current_dir(world.dir.path());
    world.isolate_command();
}

/// With pipes for all three streams.
fn start_neoc(world: &mut World, arguments: &str) -> Child {
    prepare_neoc(world, arguments);
    let pipes = world.command.stdin(Stdio::piped()).stdout(Stdio::piped());
    pipes.stderr(Stdio::piped()).spawn().unwrap()
}

/// Waits for the program to end. Kills it and fails if that takes too long. What it prints must be less than a pipe holds.
fn output_in_time(mut program: Child) -> Output {
    let start = Instant::now();
    while program.try_wait().unwrap().is_none() {
        if start.elapsed() >= TIME_TO_END {
            program.kill().unwrap();
            panic!("it goes on: {:?}", program.wait_with_output());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    program.wait_with_output().unwrap()
}

#[cfg(unix)]
#[when(regex = "^I run `neoc ([^`]+)` and send it `(SIGINT|SIGTERM)` once it has printed$")]
fn interrupt_neoc(world: &mut World, arguments: String, signal: String) {
    use std::io::Read;

    use rustix::process::{Pid, Signal, kill_process};

    let mut neoc = start_neoc(world, &arguments);
    let printed = neoc.stdout.as_mut().unwrap().read(&mut [0; 64]).unwrap();
    assert!(printed > 0, "{:?}", neoc.wait_with_output());
    let signal = if signal == "SIGINT" {
        Signal::INT
    } else {
        Signal::TERM
    };
    kill_process(Pid::from_child(&neoc), signal).unwrap();
    world.output = Some(output_in_time(neoc));
}

#[cfg(unix)]
#[then(regex = "^`(SIGINT|SIGTERM)` has ended it$")]
fn was_ended_by(world: &mut World, signal: String) {
    let number = if signal == "SIGINT" { 2 } else { 15 };
    let ended_by = std::os::unix::process::ExitStatusExt::signal(&world.output().status);
    assert_eq!(ended_by, Some(number), "{world:?}");
}

/// The file registers its tests with `@std/test`, and `lute-test.luau` runs them.
#[when(regex = "^I run Lute's test file `(.+)`$")]
fn run_lutes_tests(world: &mut World, file: String) {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2);
    let lute = repository.unwrap().join("vendor/lute");
    let mut tests = lute.join("tests").to_str().unwrap().to_owned();
    if cfg!(windows) {
        tests = tests.replace('\\', "/");
    }
    // Rust shows a text as Luau reads it. In a `.luaurc`, no path can have a `\` that stays one.
    let configuration = format!("return {{ luau = {{ aliases = {{ tests = {tests:?} }} }} }}");
    world.write(".config.luau", &configuration);
    let module = file.strip_suffix(".luau").unwrap();
    let runner = include_str!("lute-test.luau").replace("FILE", module);
    world.write("lute-test.luau", &runner);
    let runner = world.dir.path().join("lute-test.luau");
    // The flag does not hold for the programs that a test starts.
    let of_programs = "@lute/fs,@lute/io,@lute/process,@lute/system".to_owned();
    world.variables.push(("NEOC_ALLOW".to_owned(), of_programs));
    world.run_in(&lute, "neoc", &["-A", runner.to_str().unwrap()]);
}

#[when("I run the script")]
fn run_the_script(world: &mut World) {
    world.run_scripts(&["main.luau"]);
}

#[when(regex = "^a script runs `(.+)`$")]
fn a_script_runs(world: &mut World, script: String) {
    world.write("main.luau", &script);
    run_the_script(world);
}

#[when(regex = "^the same VM runs `(.+)`$")]
fn the_same_vm_runs(world: &mut World, script: String) {
    world.write("main.luau", &script);
    world.run_scripts(&["first.luau", "main.luau"]);
}

#[then(regex = "^it exits with status ([0-9]+)$")]
fn exits_with(world: &mut World, status: i32) {
    assert_eq!(world.output().status.code(), Some(status), "{world:?}");
}

#[then(regex = "^it fails with \"(.+)\"$")]
fn fails_with(world: &mut World, error: String) {
    exits_with(world, 1);
    stderr_contains(world, error);
}

#[then("the program aborts")]
fn the_program_aborts(world: &mut World) {
    let status = world.output().status;
    #[cfg(unix)]
    let aborted = std::os::unix::process::ExitStatusExt::signal(&status) == Some(6); // SIGABRT
    #[cfg(windows)]
    let aborted = status.code() == Some(0xC000_0409_u32 as i32); // What `abort` ends with.
    assert!(aborted, "{world:?}");
}

#[then(regex = "^(?:stdout is|it prints) \"(.*)\"$")]
fn stdout_is(world: &mut World, text: String) {
    assert_eq!(world.stdout(), text, "{world:?}");
}

#[then("stdout is:")]
fn stdout_is_text(world: &mut World, step: &Step) {
    stdout_is(world, normalized_output(text_of(step)));
}

#[then("stdout is \"neoc\" and the version")]
fn stdout_is_the_version(world: &mut World) {
    stdout_is(
        world,
        concat!("neoc ", env!("CARGO_PKG_VERSION")).to_owned(),
    );
}

#[then("stderr is empty")]
fn stderr_is_empty(world: &mut World) {
    assert!(world.output().stderr.is_empty(), "{world:?}");
}

#[then("stdout is empty")]
fn stdout_is_empty(world: &mut World) {
    assert!(world.output().stdout.is_empty(), "{world:?}");
}

#[then(regex = "^it prints a line containing \"(.+)\"$")]
fn prints_a_line_containing(world: &mut World, text: String) {
    let stdout = world.stdout();
    assert!(stdout.lines().any(|line| line.contains(&text)), "{world:?}");
}

#[then(regex = "^stderr contains \"(.+)\"$")]
fn stderr_contains(world: &mut World, text: String) {
    assert!(world.stderr().contains(&text), "{world:?}");
}

#[then("stderr contains:")]
fn stderr_contains_text(world: &mut World, step: &Step) {
    stderr_contains(world, normalized_output(text_of(step)));
}

#[then("stderr says what the system has against it")]
fn stderr_has_a_reason(world: &mut World) {
    let stderr = world.stderr();
    let (_, reason) = stderr.split_once("/native.luau': ").expect(&stderr);
    // Without a reason, only the name of the system's function would be there, as in `dlopen failed`.
    assert!(!reason.trim_end().ends_with("failed"), "{reason}");
}

#[then(regex = "^stderr does not contain \"(.+)\"$")]
fn stderr_does_not_contain(world: &mut World, text: String) {
    assert!(!world.stderr().contains(&text), "{world:?}");
}

#[then(regex = "^it succeeds with a performance target of ([0-9]+) ms$")]
fn performance_target(world: &mut World, limit: u64) {
    assert!(world.output().status.success(), "{world:?}");
    if check_speed() {
        finishes_within(world, limit);
    }
}

#[then(regex = "^it finishes within ([0-9]+) ms$")]
fn finishes_within(world: &mut World, limit: u64) {
    let run = |_| {
        let start = Instant::now();
        let output = world.command.output().unwrap();
        let time = start.elapsed();
        assert!(output.status.success(), "{output:?}");
        time
    };
    let limit = Duration::from_millis(limit);
    let mut fastest = Duration::MAX;
    let start = Instant::now();
    let runs = (0..MOST_TIMED_RUNS).take_while(|_| start.elapsed() < TIME_FOR_TIMED_RUNS);
    let is_within = runs.map(run).any(|time| {
        fastest = fastest.min(time);
        time <= limit
    });
    println!("the fastest run took {fastest:.1?}, limit {limit:?}");
    assert!(is_within);
}

fn check_speed() -> bool {
    env::var("NEOC_CHECK_SPEED").as_deref() == Ok("1")
}

fn build_programs() {
    let status = Command::new(env!("CARGO"))
        .args(["build", "--release"])
        .args(["--package", "neoc-cli", "--bin", "neoc"])
        .args(["--package", "luau-vm", "--example", "program"])
        .args(["--package", "neoc-module", "--example", "pears"])
        .args(["--package", "neoc-module", "--example", "glob"])
        .args(["--package", "neoc-module", "--example", "shelf"])
        .args(["--package", "neoc-module", "--example", "stock"])
        .args(["--package", "neoc-module", "--example", "clock"])
        .args(["--package", "neoc-module", "--example", "timer"])
        .args(["--package", "neoc-module", "--example", "oven"])
        .args(["--package", "neoc-module", "--example", "hive"])
        .args(["--package", "neoc-module", "--example", "nursery"])
        .args(["--package", "neoc-module", "--example", "satchel"])
        .args(["--package", "neoc-module", "--example", "ledger"])
        .args(["--package", "neoc-module", "--example", "sluice"])
        .args(["--package", "neoc-module", "--example", "no_module"])
        .args(["--target-dir", TARGET])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .unwrap();
    assert!(status.success(), "the programs did not build");
}

fn main() {
    static LEFT_OUT: AtomicUsize = AtomicUsize::new(0);

    build_programs();
    let native = luau_vm::Vm::supports_native_code();
    let performance_only = check_speed();
    let mut options = cli::Opts::<_, _, _, cli::Empty>::parsed();
    // Cucumber would take a name in place of the filter below, and run what is not built or not tested here.
    let name = options.re_filter.take();
    let has_name = move |other: &str| name.as_ref().is_none_or(|name| name.is_match(other));
    let run = World::cucumber()
        .max_concurrent_scenarios(1) // Nothing else may run while one is timed.
        .fail_on_skipped_with(|_, _, _| true)
        .with_cli(options)
        .filter_run(FEATURES, move |feature, rule, scenario| {
            let rule = rule.iter().flat_map(|rule| &rule.tags);
            let tags = rule.chain(&feature.tags).chain(&scenario.tags);
            let has_tag = |tag: &str| tags.clone().any(|other| other == tag);
            // The features of these have tests in their own crates.
            let of_others = [
                "app-databases",
                "module-bindgen",
                "neoc-install",
                "neocloud",
                "sqlx-module",
            ];
            let is_of_neoc = !of_others.into_iter().any(has_tag);
            let is_left_out = has_tag("next")
                || (has_tag("native") && !native)
                || (has_tag("unix") && cfg!(windows));
            LEFT_OUT.fetch_add((is_of_neoc && is_left_out).into(), Ordering::Relaxed);
            let selected = !performance_only || has_tag("performance");
            is_of_neoc && !is_left_out && selected && has_name(&scenario.name)
        });
    let result = futures::executor::block_on(run);

    println!(
        "{} scenarios left out: @next, @native where Luau makes no native code, and @unix on Windows",
        LEFT_OUT.load(Ordering::Relaxed)
    );
    assert!(!result.execution_has_failed(), "the spec is not met");
    assert!(result.passed_steps() > 0, "no scenario ran");
}
