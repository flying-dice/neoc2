//! Steps for an assistant. It is the example `operator` of `neocloud-mcp`, a client that starts the real `neocloud mcp` for each call.

use std::{
    fs,
    io::BufReader,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

use cucumber::{given, then, when};
use serde_json::Value;

use crate::{
    World, collect,
    deploying::{TOKEN, archive_of, call, with_token},
    postgresql::PASSWORD,
};

/// What no assistant may get: a wrong token that a scenario sends, a password in an app or a URL, and that of the database, also as in a URL.
const CREDENTIALS: [&str; 4] = ["guessed", "hunter2", PASSWORD, "only%20for%20tests"];

/// What the client shows in place of the token. It has to have nothing to hide, or an assistant without this would get the token.
const REDACTED: &str = "[redacted]";

#[derive(Debug, Default)]
pub struct Assistant {
    /// That of the server if there is none.
    token: Option<String>,
    /// That of the server if there is none.
    url: Option<String>,
    /// Of the last call.
    outcome: Option<Outcome>,
}

#[derive(Debug)]
struct Outcome {
    succeeded: bool,
    stdout: String,
    stderr: String,
}

/// Builds the client once, and returns where Cargo says that it is, which depends on its settings.
fn operator() -> &'static Path {
    static OPERATOR: OnceLock<PathBuf> = OnceLock::new();
    OPERATOR.get_or_init(|| {
        let output = Command::new(env!("CARGO"))
            .args(["build", "--locked", "--package", "neocloud-mcp"])
            .args(["--example", "operator"])
            .arg("--message-format=json-render-diagnostics")
            .args(["--target-dir", concat!(env!("CARGO_TARGET_TMPDIR"), "/..")])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        assert!(output.status.success(), "the client did not build");
        let messages = serde_json::Deserializer::from_slice(&output.stdout).into_iter::<Value>();
        let mut files = messages
            .map(Result::unwrap)
            .filter(|message| message["target"]["name"] == "operator")
            .filter_map(|message| message["executable"].as_str().map(PathBuf::from));
        files.next().expect("Cargo names the client")
    })
}

/// The token of the server is also an ordinary word, so it counts only as a word of its own.
fn has_no_credential(text: &str) {
    for credential in CREDENTIALS {
        assert!(!text.contains(credential), "`{credential}` is in: {text}");
    }
    let mut words = text.split(|letter: char| !letter.is_alphanumeric());
    assert!(!words.any(|word| word == TOKEN), "the token is in: {text}");
}

impl World {
    /// Runs the client to its end. Nothing that it prints may have a credential.
    fn ask_assistant(&mut self, arguments: &[&str]) {
        /// A change can take long on a busy computer.
        const LONGEST_WAIT: Duration = Duration::from_secs(120);

        let server = format!("http://{}", self.server().address());
        let url = self.assistant.url.as_deref().unwrap_or(&server);
        let token = self.assistant.token.as_deref().unwrap_or(TOKEN);
        let mut client = Command::new(operator())
            .args(arguments)
            .current_dir(self.dir.path())
            .env("NEOCLOUD_BIN", env!("CARGO_BIN_EXE_neocloud"))
            .env("NEOCLOUD_URL", url)
            .env("NEOCLOUD_API_TOKEN", token)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (stdout, stdout_reader) = collect(BufReader::new(client.stdout.take().unwrap()));
        let (stderr, stderr_reader) = collect(BufReader::new(client.stderr.take().unwrap()));
        let start = Instant::now();
        let status = loop {
            if let Some(status) = client.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() >= LONGEST_WAIT {
                client.kill().unwrap();
                client.wait().unwrap();
                let stderr = stderr.lock().unwrap();
                panic!("{arguments:?} goes on: {stderr}");
            }
            thread::sleep(Duration::from_millis(10));
        };
        stdout_reader.join().unwrap();
        stderr_reader.join().unwrap();
        let outcome = Outcome {
            succeeded: status.success(),
            stdout: stdout.lock().unwrap().clone(),
            stderr: stderr.lock().unwrap().replace(REDACTED, token),
        };
        has_no_credential(&outcome.stdout);
        has_no_credential(&outcome.stderr);
        self.assistant.outcome = Some(outcome);
    }

    fn assistant_outcome(&self) -> &Outcome {
        let outcome = self.assistant.outcome.as_ref();
        outcome.expect("the assistant was asked nothing")
    }

    /// What a call that succeeded gave.
    fn assistant_answer(&self) -> Value {
        let outcome = self.assistant_outcome();
        assert!(outcome.succeeded, "{outcome:?}");
        serde_json::from_str(&outcome.stdout).unwrap_or_else(|error| panic!("{error}: {outcome:?}"))
    }

    /// What the same server gives an operator without the assistant.
    fn api_answer(&self, sent: &str) -> Value {
        let response = call(&self.server().address(), sent, &with_token(), b"");
        assert_eq!(response.status, 200, "{response:?}");
        serde_json::from_str(&response.body).unwrap()
    }
}

#[given(regex = "^the assistant has the token `(.+)`$")]
fn has_token(world: &mut World, token: String) {
    world.assistant.token = Some(token);
}

#[given(regex = "^the server of the assistant is at `(.+)`$")]
fn is_at(world: &mut World, url: String) {
    world.assistant.url = Some(url);
}

#[when(regex = "^the assistant calls `(.+)`$")]
fn calls(world: &mut World, arguments: String) {
    let arguments: Vec<_> = arguments.split_whitespace().collect();
    world.ask_assistant(&arguments);
}

#[given(regex = "^an archive `(.+)` of the folder `(.+)`$")]
fn an_archive(world: &mut World, file: String, folder: String) {
    let archive = archive_of(world, &folder);
    fs::write(world.dir.path().join(file), archive).unwrap();
}

#[when(regex = "^the assistant deploys the folder `(.+)` as `(.+)`$")]
fn deploys(world: &mut World, folder: String, app: String) {
    let file = format!("{folder}.tar.gz");
    an_archive(world, file.clone(), folder);
    world.ask_assistant(&["deploy_app", &app, &file]);
}

#[then(regex = "^the assistant has only the tools `(.+)`$")]
fn has_tools(world: &mut World, expected: String) {
    world.ask_assistant(&["tools"]);
    let tools = world.assistant_answer();
    let tools = tools.as_array().unwrap().iter();
    let mut tools: Vec<_> = tools.map(|tool| tool.as_str().unwrap()).collect();
    let mut expected: Vec<_> = expected.split(", ").collect();
    // MCP gives them no order.
    tools.sort_unstable();
    expected.sort_unstable();
    assert_eq!(tools, expected);
}

#[then(regex = "^its answer is what `([^`]+)` answers$")]
fn answer_is(world: &mut World, sent: String) {
    assert_eq!(world.assistant_answer(), world.api_answer(&sent));
}

#[then(regex = "^its answer has what `([^`]+)` answers as `([^`]+)`$")]
fn answer_has(world: &mut World, sent: String, field: String) {
    assert_eq!(world.assistant_answer()[&field], world.api_answer(&sent));
}

#[then(regex = "^its answer names `(.+)`$")]
fn answer_names(world: &mut World, text: String) {
    let answer = world.assistant_answer().to_string();
    assert!(answer.contains(&text), "{answer}");
}

#[then(regex = "^its answer says that version ([0-9]+) of `(.+)` runs$")]
fn answer_says_what_runs(world: &mut World, version: u64, app: String) {
    let answer = world.assistant_answer();
    assert_eq!(answer["name"], app, "{answer}");
    assert_eq!(answer["version"], version, "{answer}");
    assert_eq!(answer["state"], "running", "{answer}");
}

#[then(regex = "^the assistant is refused with ([0-9]+)$")]
fn is_refused_with(world: &mut World, status: String) {
    is_refused(world);
    let stderr = &world.assistant_outcome().stderr;
    let mut numbers = stderr.split(|letter: char| !letter.is_ascii_alphanumeric());
    assert!(numbers.any(|number| number == status), "{stderr}");
}

#[then("the assistant is refused")]
fn is_refused(world: &mut World) {
    let outcome = world.assistant_outcome();
    assert!(!outcome.succeeded, "{outcome:?}");
    assert!(!outcome.stderr.trim().is_empty(), "it does not say why");
}
