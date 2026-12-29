//! Steps for what a client can rely on: the examples of the contract, and that no credential comes out.

use std::{fs, process::Command};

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
        .output()
        .unwrap();
    world.examples = Some(output);
}

/// The times are of now, so their digits become 0.
fn without_times(printed: &str) -> String {
    let mut parts: Vec<String> = printed.split('"').map(str::to_owned).collect();
    // Such as `"live_at":"2026-12-29T04:47:06Z"`.
    for value in 2..parts.len() {
        if ["deployed_at", "live_at"].contains(&parts[value - 2].as_str()) {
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
    assert!(output.stdout.is_empty(), "{output:?}");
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
