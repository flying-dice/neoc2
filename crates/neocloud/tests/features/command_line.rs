//! The steps of the feature about the command line.

use std::{
    fs,
    process::{Child, Command, ExitStatus, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use cucumber::{gherkin::Step, then, when};

use crate::World;

/// For command lines with which it ends by itself. What it prints must be less than a pipe holds.
#[when(regex = "^I run `neocloud ?(.*)` to its end$")]
fn run_to_its_end(world: &mut World, arguments: String) {
    let command = world.command(&arguments);
    run_command(world, command);
}

#[when(regex = "^in the folder `(.+)`, I run `neocloud init`$")]
fn init_in_folder(world: &mut World, folder: String) {
    let mut command = world.command("init");
    command.current_dir(world.dir.path().join(folder));
    run_command(world, command);
}

fn run_command(world: &mut World, mut command: Command) {
    let mut process = command
        .env_remove("NEOCLOUD_API_TOKEN")
        .env("NEOCLOUD_LISTEN", "127.0.0.1:0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    end_in_time(&mut process, TIME_TO_END);
    world.output = Some(process.wait_with_output().unwrap());
}

/// For a program that waits for no server.
const TIME_TO_END: Duration = Duration::from_secs(10);

/// Waits for the program to end. Kills it and fails if that takes too long.
pub fn end_in_time(process: &mut Child, time_to_end: Duration) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = process.try_wait().unwrap() {
            return status;
        }
        if start.elapsed() >= time_to_end {
            process.kill().unwrap();
            panic!("it goes on");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn output(world: &World) -> &Output {
    world.output.as_ref().expect("nothing was run")
}

fn stdout(world: &World) -> String {
    String::from_utf8(output(world).stdout.clone()).unwrap()
}

fn stderr(world: &World) -> String {
    String::from_utf8(output(world).stderr.clone()).unwrap()
}

#[then(regex = "^it exits with status ([0-9]+)$")]
fn exits_with(world: &mut World, expected: i32) {
    let output = output(world);
    assert_eq!(output.status.code(), Some(expected), "{output:?}");
}

#[then("stdout is empty")]
fn stdout_is_empty(world: &mut World) {
    assert_eq!(stdout(world), "");
}

#[then("stderr is empty")]
fn stderr_is_empty(world: &mut World) {
    assert_eq!(stderr(world), "");
}

#[then(regex = "^stderr is \"(.+)\"$")]
fn stderr_is(world: &mut World, line: String) {
    assert_eq!(stderr(world), format!("{line}\n"));
}

#[then(regex = "^stderr starts with \"(.+)\", and shows the usage$")]
fn stderr_shows_the_usage(world: &mut World, problem: String) {
    let stderr = stderr(world);
    let start = format!("{problem}\nusage: neocloud");
    assert!(stderr.starts_with(&start), "{stderr}");
}

#[then("stdout is \"neocloud\" and the version")]
fn stdout_is_the_version(world: &mut World) {
    let version = concat!("neocloud ", env!("CARGO_PKG_VERSION"), "\n");
    assert_eq!(stdout(world), version);
}

#[then(regex = "^stdout contains \"(.+)\"$")]
fn stdout_contains(world: &mut World, text: String) {
    let stdout = stdout(world);
    assert!(stdout.contains(&text), "{stdout}");
}

#[then(regex = "^stdout does not contain \"(.+)\"$")]
fn stdout_does_not_contain(world: &mut World, text: String) {
    let stdout = stdout(world);
    assert!(!stdout.contains(&text), "{stdout}");
}

#[then(regex = "^the file `(.+)` is:$")]
fn file_is(world: &mut World, file: String, step: &Step) {
    let content = fs::read_to_string(world.dir.path().join(file)).unwrap();
    let expected = step.docstring().unwrap().trim_start_matches('\n');
    assert_eq!(content.trim_end(), expected.trim_end());
}

#[then(regex = "^there is no `(.+)`$")]
fn is_not_there(world: &mut World, path: String) {
    let path = world.dir.path().join(path);
    assert!(path.symlink_metadata().is_err(), "{}", path.display());
}

#[cfg(unix)]
#[when(regex = "^I send NeoCloud `(SIGINT|SIGTERM)`$")]
fn send_signal(world: &mut World, signal: String) {
    // Only once it serves.
    world.server().address();
    let name = signal.strip_prefix("SIG").unwrap();
    let kill = format!("kill -{name} {}", world.server().process.id());
    let mut shell = std::process::Command::new("sh");
    assert!(shell.args(["-c", &kill]).status().unwrap().success());
}

#[cfg(unix)]
#[then(regex = "^`(SIGINT|SIGTERM)` has ended NeoCloud$")]
fn has_ended(world: &mut World, signal: String) {
    let number = if signal == "SIGINT" { 2 } else { 15 };
    let process = &mut world.server.as_mut().unwrap().process;
    let status = end_in_time(process, TIME_TO_END);
    let ended_by = std::os::unix::process::ExitStatusExt::signal(&status);
    assert_eq!(ended_by, Some(number), "{status}");
}
