//! Steps for what operators read about the server and its apps, and for test requests.

use std::{
    thread,
    time::{Duration, Instant},
};

use cucumber::{then, when};
use serde_json::{Value, json};

use crate::{
    World,
    contract::without_times,
    deploying::{call, with_token},
};

/// The digits of each time are 0 in `body`.
#[then(regex = "^the API answers ([0-9]+), apart from the times, with `(.*)`$")]
fn api_answers_without_times(world: &mut World, status: u16, body: String) {
    let response = world.last_response.as_ref().unwrap();
    assert_eq!(response.status, status, "{response:?}");
    assert_eq!(without_times(&response.body), body);
}

/// What an app reports comes from another thread than its answer.
#[then(regex = "^soon `(GET /api/[^ ]+)` answers, apart from the times, with `(.*)`$")]
fn api_soon_answers(world: &mut World, sent: String, body: String) {
    const LONGEST_WAIT: Duration = Duration::from_secs(5);

    let start = Instant::now();
    loop {
        world.send(&sent, &with_token(), b"");
        let response = world.last_response.as_ref().unwrap();
        if response.status == 200 && without_times(&response.body) == body {
            return;
        }
        assert!(start.elapsed() < LONGEST_WAIT, "{response:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[then(regex = "^that answer does not have \"(.+)\"$")]
fn answer_has_not(world: &mut World, text: String) {
    let response = world.last_response.as_ref().unwrap();
    assert!(!response.head.contains(&text), "{response:?}");
    assert!(!response.body.contains(&text), "{response:?}");
}

/// Each operation that the server names is there: it does not answer with the code `unsupported`.
#[then("the server has each operation that it names")]
fn has_each_operation(world: &mut World) {
    let response = world.last_response.as_ref().unwrap();
    let body: Value = serde_json::from_str(&response.body).unwrap();
    let operations = body["operations"].as_array().unwrap();
    assert!(!operations.is_empty());
    for operation in operations {
        // No app has this name, so none of them changes anything.
        let sent = operation.as_str().unwrap().replace("{app}", "nobody");
        let sent = sent.replace("{version}", "1");
        let answer = call(&world.server().address(), &sent, &with_token(), b"");
        assert!(!answer.body.contains("unsupported"), "{sent}: {answer:?}");
    }
}

#[then(regex = "^the server names the operation `(.+)`$")]
fn names_operation(world: &mut World, operation: String) {
    let response = world.last_response.as_ref().unwrap();
    let body: Value = serde_json::from_str(&response.body).unwrap();
    let operations = body["operations"].as_array().unwrap();
    assert!(operations.contains(&json!(operation)), "{body}");
}

#[when(regex = "^I send a test request to `(.+)` with a body of ([0-9]+) KiB$")]
fn send_large_test(world: &mut World, app: String, size: usize) {
    let body = json!({ "method": "POST", "body": "x".repeat(size << 10) }).to_string();
    let sent = format!("POST /api/apps/{app}/invoke");
    world.send(&sent, &with_token(), body.as_bytes());
}

/// An error from the SQL module has the line of the app that called it only sometimes.
#[then("the test reports a script error before version 1 starts")]
fn test_did_not_start(world: &mut World) {
    let response = world.last_response.as_ref().unwrap();
    assert_eq!(response.status, 200, "{response:?}");
    let mut body: Value = serde_json::from_str(&response.body).unwrap();
    let problem = body["problem"].as_object_mut().unwrap();
    if let Some(location) = problem.remove("location") {
        assert_eq!(location, json!({ "file": "main.luau", "line": 2 }));
    }
    let expected = json!({
        "live": false,
        "outcome": "not_started",
        "problem": { "message": "a script raised an error", "reason": "script_error" },
        "version": 1,
    });
    assert_eq!(body, expected);
}

#[then(regex = "^the test was answered with the first ([0-9]+) KiB of more$")]
fn answer_was_cut(world: &mut World, size: usize) {
    let response = world.last_response.as_ref().unwrap();
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["outcome"], "answered");
    assert_eq!(body["truncated"], true);
    assert_eq!(body["body"].as_str().unwrap().len(), size << 10);
}
