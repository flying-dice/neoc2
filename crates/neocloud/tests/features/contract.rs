//! Steps for what a client can rely on: the examples of the contract, and that no credential comes out.

use std::{env, ffi::OsStr, fs, os::unix::fs::PermissionsExt, process::Command};

use cucumber::{gherkin::Step, then, when};

use crate::{World, deploying::TOKEN, postgresql::PASSWORD};

const CONTRACT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/neocloud-api.md");

/// The token, a wrong one that a scenario sends, and the passwords of the databases, also as in a URL.
const CREDENTIALS: [&str; 5] = [TOKEN, "guessed", PASSWORD, "only%20for%20tests", "hunter2"];

/// The folder where the examples make theirs, so that what they leave behind can be seen.
const EXAMPLES_TMP: &str = "examples-tmp";

/// All `sh` blocks of the contract, as one script.
fn examples() -> String {
    let contract = fs::read_to_string(CONTRACT).unwrap();
    let blocks = contract.split("```sh\n").skip(1);
    blocks
        .map(|block| block.split_once("```").unwrap().0)
        .collect()
}

#[when("I run the examples of the contract")]
fn run_examples(world: &mut World) {
    run_examples_with_path(world, &env::var_os("PATH").unwrap());
}

/// A `curl` that comes first on the PATH sends one request to where nothing listens.
#[when(regex = r"^I run the examples of the contract, and the network fails at request (\d+)$")]
fn run_examples_on_a_failing_network(world: &mut World, request: u32) {
    let path = env::var_os("PATH").unwrap();
    let mut folders: Vec<_> = env::split_paths(&path).collect();
    let mut curls = folders.iter().map(|folder| folder.join("curl"));
    let curl = curls.find(|curl| curl.is_file()).expect("no curl");
    let failing = world.dir.path().join("failing-network");
    fs::create_dir(&failing).unwrap();
    let shim = format!(
        r#"#!/bin/sh
calls=$(($(cat "$0.calls" 2>/dev/null || echo 0) + 1))
echo "$calls" > "$0.calls"
if [ "$calls" -eq {request} ]; then
  exec '{curl}' --noproxy '' --proxy http://127.0.0.1:1 "$@"
fi
exec '{curl}' "$@"
"#,
        curl = curl.display()
    );
    fs::write(failing.join("curl"), shim).unwrap();
    fs::set_permissions(failing.join("curl"), fs::Permissions::from_mode(0o700)).unwrap();
    folders.insert(0, failing);
    run_examples_with_path(world, &env::join_paths(folders).unwrap());
}

fn run_examples_with_path(world: &mut World, path: &OsStr) {
    let tmp = world.dir.path().join(EXAMPLES_TMP);
    fs::create_dir(&tmp).unwrap();
    let output = Command::new("sh")
        .args(["-c", &examples()])
        .current_dir(world.dir.path())
        .env(
            "NEOCLOUD_URL",
            format!("http://{}", world.server().address()),
        )
        .env("NEOCLOUD_TOKEN", TOKEN)
        .env("TMPDIR", tmp)
        .env("PATH", path)
        .output()
        .unwrap();
    world.examples = Some(output);
}

/// The times are of now, so their digits become 0.
pub fn without_times(printed: &str) -> String {
    let mut parts: Vec<String> = printed.split('"').map(str::to_owned).collect();
    // Such as `"live_at":"2026-12-29T04:47:06Z"`.
    for value in 2..parts.len() {
        if ["at", "deployed_at", "live_at"].contains(&parts[value - 2].as_str()) {
            parts[value] = parts[value].replace(|digit: char| digit.is_ascii_digit(), "0");
        }
    }
    parts.join("\"")
}

#[then("they print:")]
fn examples_print(world: &mut World, step: &Step) {
    let output = world.examples.as_ref().expect("they have not run");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = without_times(std::str::from_utf8(&output.stdout).unwrap());
    // The parser keeps the line ending after the opening quotes.
    let expected = step.docstring().unwrap().trim_start_matches('\n');
    assert_eq!(printed.trim_end(), expected.trim_end());
}

#[then("they fail")]
fn examples_fail(world: &mut World) {
    let output = world.examples.as_ref().expect("they have not run");
    assert!(!output.status.success(), "{output:?}");
}

#[then(regex = "^they stop with \"(.+)\"$")]
fn examples_stop(world: &mut World, problem: String) {
    let output = world.examples.as_ref().expect("they have not run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{output:?}");
    assert!(stderr.contains(&problem), "{stderr}");
}

#[then(regex = "^they do not print \"(.+)\"$")]
fn examples_do_not_print(world: &mut World, text: String) {
    let output = world.examples.as_ref().expect("they have not run");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(!printed.contains(&text), "{printed}");
}

#[then("they leave no file behind")]
fn examples_leave_nothing(world: &mut World) {
    let tmp = fs::read_dir(world.dir.path().join(EXAMPLES_TMP)).unwrap();
    let left: Vec<_> = tmp.map(|entry| entry.unwrap().path()).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[then("neither their output nor their errors have the token")]
fn examples_keep_the_token(world: &mut World) {
    let output = world.examples.as_ref().expect("they have not run");
    for printed in [&output.stdout, &output.stderr] {
        let printed = String::from_utf8_lossy(printed);
        assert!(!printed.contains(TOKEN), "{printed}");
    }
}

fn has_no_credential(text: &str) {
    for credential in CREDENTIALS {
        assert!(!text.contains(credential), "`{credential}` is in: {text}");
    }
}

#[then("that answer has no credential")]
fn answer_has_none(world: &mut World) {
    let response = world.last_response.as_ref().expect("nothing was sent");
    has_no_credential(&response.head);
    has_no_credential(&response.body);
}

#[then("what the server has printed has no credential")]
fn server_printed_none(world: &mut World) {
    has_no_credential(&world.server().printed_at_all());
}
