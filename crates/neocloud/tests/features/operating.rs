//! Steps for the commands of `neocloud` that operate a server, against the real one or one that answers anything.

use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use cucumber::{given, then, when};
use serde_json::Value;

use crate::{
    World,
    command_line::{end_in_time, output},
    deploying::{TOKEN, archive_of, call, with_token},
    releases::approval_of,
};

/// What the commands bring to [`Other`]. Unlike [`TOKEN`], no answer has it for another reason.
const OTHER_TOKEN: &str = "token-5521";

/// What these steps have to remember.
#[derive(Debug, Default)]
pub struct Operating {
    other: Option<Other>,
}

/// A server that is no NeoCloud. It ends with this.
#[derive(Debug)]
struct Other {
    address: String,
    /// The requests, each with its head and body.
    received: Arc<Mutex<Vec<String>>>,
    ends: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Other {
    fn drop(&mut self) {
        self.ends.store(true, SeqCst);
        // It looks only once somebody connects. If nobody can, it has ended.
        if TcpStream::connect(&self.address).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

/// Apart from its arguments, all that a command gets.
struct Given<'a> {
    token: Option<&'a str>,
    /// `NEOCLOUD_URL`.
    url: &'a str,
    /// On stdin, which is empty without it.
    input: &'a [u8],
}

/// The server of the scenario, such as `127.0.0.1:4000`.
fn address(world: &World) -> String {
    match &world.operating.other {
        Some(other) => other.address.clone(),
        None => world.server().address(),
    }
}

/// In the steps, `ADDRESS` and `PORT` are those of the server.
fn with_address(world: &World, text: &str) -> String {
    let address = address(world);
    let (_, port) = address.rsplit_once(':').unwrap();
    text.replace("ADDRESS", &address).replace("PORT", port)
}

fn token(world: &World) -> &'static str {
    match world.operating.other {
        Some(_) => OTHER_TOKEN,
        None => TOKEN,
    }
}

fn run(world: &mut World, arguments: &str, given: &Given) {
    /// More than a change of an app takes.
    const TIME_TO_END: Duration = Duration::from_secs(60);

    let mut command = world.command(&with_address(world, arguments));
    command
        // None of these is for the commands that operate a server.
        .env_remove("NEOCLOUD_DATABASE_URL")
        .env_remove("NEOCLOUD_SECRET_KEY")
        .env_remove("NEOCLOUD_API_TOKEN")
        .env("NEOCLOUD_URL", with_address(world, given.url))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(token) = given.token {
        command.env("NEOCLOUD_API_TOKEN", token);
    }
    let mut process = command.spawn().unwrap();
    // It can end without reading it. Its end comes with the end of this statement.
    let _ = process.stdin.take().unwrap().write_all(given.input);
    end_in_time(&mut process, TIME_TO_END);
    world.output = Some(process.wait_with_output().unwrap());
}

const URL: &str = "http://ADDRESS";

fn run_with_input(world: &mut World, arguments: &str, input: &[u8]) {
    let given = Given {
        token: Some(token(world)),
        url: URL,
        input,
    };
    run(world, arguments, &given);
}

#[when(regex = "^an operator runs `neocloud ([^`]+)`$")]
fn operates(world: &mut World, arguments: String) {
    run_with_input(world, &arguments, b"");
}

/// Exactly this, with `\r` and `\n` for a carriage return and a line feed.
#[when(regex = "^an operator runs `neocloud ([^`]+)` with the input \"(.*)\"$")]
fn operates_with_input(world: &mut World, arguments: String, input: String) {
    let input = input.replace(r"\r", "\r").replace(r"\n", "\n");
    run_with_input(world, &arguments, input.as_bytes());
}

#[when(regex = "^an operator runs `neocloud ([^`]+)` with an input that is no UTF-8$")]
fn operates_with_bytes(world: &mut World, arguments: String) {
    run_with_input(world, &arguments, b"pears\xff");
}

#[when(regex = "^an operator runs `neocloud ([^`]+)` with the token `([^`]+)`$")]
fn operates_with_token(world: &mut World, arguments: String, token: String) {
    let given = Given {
        token: Some(&token),
        url: URL,
        input: b"",
    };
    run(world, &arguments, &given);
}

#[when(regex = "^an operator runs `neocloud ([^`]+)` without a token$")]
fn operates_without_token(world: &mut World, arguments: String) {
    let given = Given {
        token: None,
        url: URL,
        input: b"",
    };
    run(world, &arguments, &given);
}

#[when(regex = "^an operator runs `neocloud ([^`]+)` with `NEOCLOUD_URL` as `([^`]+)`$")]
fn operates_at(world: &mut World, arguments: String, url: String) {
    let given = Given {
        token: Some(token(world)),
        url: &url,
        input: b"",
    };
    run(world, &arguments, &given);
}

/// With what the source shows now, as an operator does who has looked at it.
#[when(regex = "^an operator approves `([^`]+)` of `([^`]+)` with `(.+)`$")]
fn approves(world: &mut World, tag: String, app: String, grants: String) {
    let approval = approval_of(world, &app, &tag, &grants).to_string();
    run_with_input(world, &format!("promote {app}"), approval.as_bytes());
}

#[given(regex = "^I pack the folder `([^`]+)` as `([^`]+)`$")]
#[when(regex = "^I pack the folder `([^`]+)` as `([^`]+)`$")]
fn pack(world: &mut World, folder: String, file: String) {
    let archive = archive_of(world, &folder);
    fs::write(world.dir.path().join(file), archive).unwrap();
}

/// The JSON that a command has printed in one line, without spaces between its parts.
fn printed(world: &World) -> Value {
    let output = output(world);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    let line = stdout.strip_suffix('\n').expect("the line has no end");
    let value: Value = serde_json::from_str(line).unwrap();
    // The fields can be in any order.
    assert_eq!(line.len(), value.to_string().len(), "{line}");
    value
}

#[then(regex = "^it prints `(.+)`$")]
fn prints(world: &mut World, expected: String) {
    let expected: Value = serde_json::from_str(&expected).unwrap();
    assert_eq!(printed(world), expected);
}

#[then(regex = "^it prints what `(GET [^`]+)` answers$")]
fn prints_answer(world: &mut World, sent: String) {
    let response = call(&world.server().address(), &sent, &with_token(), b"");
    assert_eq!(response.status, 200, "{response:?}");
    let expected: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(printed(world), expected);
}

#[then("it fails, and says so only on stderr")]
fn fails_on_stderr(world: &mut World) {
    let output = output(world);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(!output.stderr.is_empty(), "it does not say why");
}

#[then(regex = "^the operator is told \"(.+)\"$")]
fn is_told(world: &mut World, problem: String) {
    let stderr = String::from_utf8_lossy(&output(world).stderr);
    assert!(stderr.contains(&problem), "{stderr}");
}

#[then(regex = "^neither stdout nor stderr has \"(.+)\"$")]
fn has_not_printed(world: &mut World, text: String) {
    let output = output(world);
    for printed in [&output.stdout, &output.stderr] {
        let printed = String::from_utf8_lossy(printed);
        assert!(!printed.contains(&text), "{printed}");
    }
}

/// It also leads to another path, which only matters to a client with a status such as 307.
#[given(regex = "^another server that answers ([0-9]+) with `(.+)`$")]
fn another_server(world: &mut World, status: u16, body: String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let received = Arc::<Mutex<Vec<String>>>::default();
    let all = received.clone();
    let answer = format!(
        "HTTP/1.1 {status} private-5521\r\nLocation: /elsewhere\r\nX-Kind: private-5521\r\n\
        Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let ends = Arc::<AtomicBool>::default();
    let has_to_end = ends.clone();
    let thread = thread::spawn(move || {
        for stream in listener.incoming() {
            if has_to_end.load(SeqCst) {
                return;
            }
            let mut stream = stream.unwrap();
            let request = read_request(&mut stream);
            if !request.is_empty() {
                let request = String::from_utf8_lossy(&request).into_owned();
                all.lock().unwrap().push(request);
            }
            // The client can have gone.
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    world.operating.other = Some(Other {
        address,
        received,
        ends,
        thread: Some(thread),
    });
}

/// All of it, or the client could lose the answer.
fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let timeout = Some(Duration::from_secs(5));
    stream.set_read_timeout(timeout).unwrap();
    let mut request = Vec::new();
    let mut part = [0; 4096];
    while !is_whole(&request) {
        match stream.read(&mut part) {
            Ok(0) | Err(_) => break,
            Ok(size) => request.extend_from_slice(&part[..size]),
        }
    }
    request
}

fn is_whole(request: &[u8]) -> bool {
    const END: &[u8] = b"\r\n\r\n";

    let Some(end) = request.windows(END.len()).position(|part| part == END) else {
        return false;
    };
    let body = &request[end + END.len()..];
    let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
    if head.contains("transfer-encoding: chunked") {
        return body.ends_with(b"0\r\n\r\n");
    }
    let mut lines = head.lines();
    let length = lines.find_map(|line| line.strip_prefix("content-length:"));
    body.len() >= length.map_or(0, |length| length.trim().parse().unwrap())
}

fn received(world: &World) -> Vec<String> {
    let other = world.operating.other.as_ref().expect("there is no other");
    other.received.lock().unwrap().clone()
}

/// `sent` is a method and a path, with the query if there is one.
#[then(regex = "^that server got only `([A-Z]+ [^`]+)`, with the token$")]
fn got_only(world: &mut World, sent: String) {
    let received = received(world);
    let [request] = received.as_slice() else {
        panic!("it did not get one request: {received:?}");
    };
    assert!(
        request.starts_with(&format!("{sent} HTTP/1.1\r\n")),
        "{request}"
    );
    let has_token = request.lines().any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.eq_ignore_ascii_case("authorization")
                && value.trim() == format!("Bearer {OTHER_TOKEN}")
        })
    });
    assert!(has_token, "{request}");
}

#[then("that server got no request")]
fn got_nothing(world: &mut World) {
    assert_eq!(received(world), Vec::<String>::new());
}
