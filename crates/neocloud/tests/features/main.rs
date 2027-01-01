//! Runs the features about NeoCloud against the real program, from outside.

#[cfg(unix)]
mod access;
mod client;
mod command_line;
#[cfg(unix)]
mod contract;
// The servers that NeoCloud runs on are tested on Linux, as in CI.
#[cfg(unix)]
mod deploying;
#[cfg(unix)]
mod diagnosing;
#[cfg(unix)]
mod mcp;
#[cfg(unix)]
mod neighbours;
#[cfg(unix)]
mod operating;
#[cfg(unix)]
mod releases;
#[cfg(unix)]
mod releasing;
// As for the tests of `app-databases`.
#[cfg(unix)]
#[path = "../../../app-databases/tests/features/server.rs"]
mod postgresql;

use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::TcpStream,
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use cucumber::{World as _, cli, gherkin::Step, given, then, when, writer::Stats as _};
use tempfile::TempDir;

use client::{Response, open, request};

const FEATURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../requirements/features");

#[derive(Debug, cucumber::World)]
#[world(init = Self::new)]
struct World {
    dir: TempDir,
    server: Option<Server>,
    /// Of a program that ran to its end, and is no server.
    output: Option<Output>,
    #[cfg(unix)]
    postgresql: Option<postgresql::Server>,
    database_url: String,
    last_response: Option<Response>,
    /// Of an app, from the list of apps.
    #[cfg(unix)]
    seen_revision: String,
    under_way: Option<JoinHandle<Response>>,
    /// Connections whose requests the server holds on to.
    holding: Vec<TcpStream>,
    #[cfg(unix)]
    clients: Option<neighbours::Clients>,
    #[cfg(unix)]
    operating: operating::Operating,
    #[cfg(unix)]
    releasing: releasing::Releasing,
    #[cfg(unix)]
    holds_lock: Option<sqlx::PgConnection>,
    /// What the examples of the contract have printed.
    #[cfg(unix)]
    examples: Option<std::process::Output>,
    #[cfg(unix)]
    assistant: mcp::Assistant,
    /// In KiB, of the program.
    peak_memory: usize,
}

impl World {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
            server: None,
            output: None,
            #[cfg(unix)]
            postgresql: None,
            database_url: String::new(),
            last_response: None,
            #[cfg(unix)]
            seen_revision: String::new(),
            under_way: None,
            holding: Vec::new(),
            #[cfg(unix)]
            clients: None,
            #[cfg(unix)]
            operating: operating::Operating::default(),
            #[cfg(unix)]
            releasing: releasing::Releasing::default(),
            #[cfg(unix)]
            holds_lock: None,
            #[cfg(unix)]
            examples: None,
            #[cfg(unix)]
            assistant: mcp::Assistant::default(),
            peak_memory: 0,
        }
    }

    fn command(&self, arguments: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_neocloud"));
        command
            .args(arguments.split_whitespace())
            .env("NEOCLOUD_DATABASE_URL", &self.database_url)
            .current_dir(self.dir.path());
        command
    }

    fn server(&self) -> &Server {
        self.server.as_ref().expect("nothing was run")
    }

    fn check(&mut self, method: &str, path: &str, head: &str, body: &str, status: u16) -> &str {
        let response = request(
            &self.server().address(),
            method,
            path,
            head,
            body.as_bytes(),
        );
        assert_eq!(response.status, status, "{response:?}");
        &self.last_response.insert(response).body
    }
}

/// The program that runs. It ends with this.
#[derive(Debug)]
struct Server {
    process: Child,
    /// What it has said before `first_line`.
    #[cfg_attr(not(unix), allow(dead_code))]
    before: String,
    /// What it says once it can answer. Empty if it has ended without.
    first_line: String,
    /// What comes after that line.
    stdout: Arc<Mutex<String>>,
    stderr: Arc<Mutex<String>>,
    stderr_reader: Option<JoinHandle<()>>,
}

impl Server {
    fn start(world: &World, arguments: &str) -> Self {
        Self::run(world.command(arguments))
    }

    fn run(mut command: Command) -> Self {
        let mut process = command
            .env("NEOCLOUD_LISTEN", "127.0.0.1:0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let errors = BufReader::new(process.stderr.take().unwrap());
        let (stderr, stderr_reader) = collect(errors);
        let mut before = String::new();
        let mut first_line = String::new();
        let mut stdout = BufReader::new(process.stdout.take().unwrap());
        // The app can print before.
        while !first_line.contains(" is at http://") {
            before.push_str(&first_line);
            first_line.clear();
            if stdout.read_line(&mut first_line).unwrap() == 0 {
                break;
            }
        }
        // So that the program can go on to print.
        let (stdout, _) = collect(stdout);
        Self {
            process,
            before,
            first_line,
            stdout,
            stderr,
            stderr_reader: Some(stderr_reader),
        }
    }

    /// All of stdout and stderr, as far as it has come.
    #[cfg(unix)]
    fn printed_at_all(&self) -> String {
        let stdout = self.stdout.lock().unwrap();
        let stderr = self.stderr.lock().unwrap();
        [self.before.as_str(), &self.first_line, &stdout, &stderr].concat()
    }

    /// Such as `127.0.0.1:4000`.
    fn address(&self) -> String {
        let (_, url) = self.first_line.split_once("http://").unwrap_or_else(|| {
            panic!("it does not serve: {}", self.stderr.lock().unwrap());
        });
        url.split('/').next().unwrap().to_owned()
    }

    fn wait_for_end(&mut self) -> (ExitStatus, String) {
        assert_eq!(self.first_line, "", "it has started");
        let status = self.process.wait().unwrap();
        if let Some(reader) = self.stderr_reader.take() {
            reader.join().unwrap();
        }
        (status, self.stderr.lock().unwrap().clone())
    }
}

/// Reads all of it on a thread of its own.
fn collect(mut lines: impl BufRead + Send + 'static) -> (Arc<Mutex<String>>, JoinHandle<()>) {
    let text = Arc::<Mutex<String>>::default();
    let all = text.clone();
    let reader = thread::spawn(move || {
        let mut line = String::new();
        while lines.read_line(&mut line).is_ok_and(|size| size > 0) {
            all.lock().unwrap().push_str(&line);
            line.clear();
        }
    });
    (text, reader)
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn cores() -> usize {
    thread::available_parallelism().unwrap().get()
}

#[given(regex = "^a file `(.+)` containing:$")]
#[when(regex = "^I save the file `(.+)` containing:$")]
fn a_file(world: &mut World, file: String, step: &Step) {
    let path = world.dir.path().join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // The parser keeps the line ending after the opening quotes.
    fs::write(path, step.docstring().unwrap().trim_start_matches('\n')).unwrap();
}

#[given(regex = "^a link `(.+)` to `(.+)`$")]
fn a_link(world: &mut World, link: String, file: String) {
    let link = world.dir.path().join(link);
    let file = world.dir.path().join(file);
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(file, link).unwrap();
    #[cfg(windows)]
    if file.is_dir() {
        std::os::windows::fs::symlink_dir(file, link).unwrap();
    } else {
        std::os::windows::fs::symlink_file(file, link).unwrap();
    }
}

#[cfg(unix)]
#[given("a PostgreSQL for apps")]
fn a_postgresql(world: &mut World) {
    let server = postgresql::Server::start();
    let address = sqlx::ConnectOptions::to_url_lossy(&server.administrator());
    world.database_url = address.into();
    world.postgresql = Some(server);
}

#[given(regex = "^`NEOCLOUD_DATABASE_URL` is `(.+)`$")]
fn database_url_is(world: &mut World, address: String) {
    world.database_url = address;
}

#[when(regex = "^I run `neocloud (.+)`$")]
fn run(world: &mut World, arguments: String) {
    world.server = Some(Server::start(world, &arguments));
}

#[then(regex = "^NeoCloud says that `(.+)` is at `(.+)`$")]
fn says_where(world: &mut World, app: String, path: String) {
    let server = world.server();
    let expected = format!("{app} is at http://{}{path}\n", server.address());
    assert_eq!(server.first_line, expected);
}

#[then(regex = "^it fails with \"(.+)\"$")]
fn fails(world: &mut World, error: String) {
    let (status, stderr) = world.server.as_mut().unwrap().wait_for_end();
    assert!(!status.success());
    assert!(stderr.contains(&error), "{stderr}");
}

#[then(regex = "^`GET (.+)` answers ([0-9]+) with \"(.*)\"$")]
fn answers(world: &mut World, path: String, status: u16, body: String) {
    assert_eq!(world.check("GET", &path, "", "", status), body);
}

/// The whole file, with its last line ending.
#[then(regex = "^`GET (.+)` answers with the file `(.+)`$")]
fn answers_with_file(world: &mut World, path: String, file: String) {
    let expected = fs::read_to_string(world.dir.path().join(file)).unwrap();
    assert_eq!(world.check("GET", &path, "", "", 200), expected);
}

/// Asks again until the answer is this one, as after a change of the app's files.
fn soon_answers(world: &World, path: &str, status: u16, body: &str) {
    const LONGEST_WAIT: Duration = Duration::from_secs(20);

    let address = world.server().address();
    let start = Instant::now();
    loop {
        let response = request(&address, "GET", path, "", b"");
        if response.status == status && response.body == body {
            return;
        }
        assert!(start.elapsed() < LONGEST_WAIT, "{response:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[then(regex = "^soon `GET (.+)` answers ([0-9]+) with \"(.*)\"$")]
fn soon_answers_with(world: &mut World, path: String, status: u16, body: String) {
    soon_answers(world, &path, status, &body);
}

#[then(regex = "^soon `GET (.+)` answers with the file `(.+)`$")]
fn soon_answers_with_file(world: &mut World, path: String, file: String) {
    let expected = fs::read_to_string(world.dir.path().join(file)).unwrap();
    soon_answers(world, &path, 200, &expected);
}

#[then(regex = "^([0-9]+) times `GET (.+)` answers ([0-9]+) with \"(.*)\"$")]
fn answers_again(world: &mut World, count: usize, path: String, status: u16, body: String) {
    for _ in 0..count {
        assert_eq!(world.check("GET", &path, "", "", status), body);
    }
}

/// The most memory that the program has had at once, in KiB. Only Linux says it so.
fn peak_memory(world: &World) -> usize {
    let file = format!("/proc/{}/status", world.server().process.id());
    let status = fs::read_to_string(file).unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let kib = line.and_then(|line| line.trim().strip_suffix(" kB"));
    kib.unwrap().parse().unwrap()
}

#[when("I note the most memory that NeoCloud has had")]
fn notes_memory(world: &mut World) {
    world.peak_memory = peak_memory(world);
}

#[then(regex = "^the most memory that NeoCloud has had grew by less than ([0-9]+) MiB$")]
fn memory_grew(world: &mut World, most: usize) {
    let grown = peak_memory(world) - world.peak_memory;
    assert!(grown < most << 10, "it grew by {grown} KiB");
}

#[then(
    regex = "^`([A-Za-z]+) (.+)` with the header `(.+)` and the body \"(.+)\" answers ([0-9]+) with \"(.*)\"$"
)]
fn answers_to_body(
    world: &mut World,
    method: String,
    path: String,
    header: String,
    sent: String,
    status: u16,
    body: String,
) {
    let head = format!("{header}\r\nContent-Length: {}\r\n", sent.len());
    assert_eq!(world.check(&method, &path, &head, &sent, status), body);
}

#[then(regex = "^`POST (.+)` with a body of ([0-9]+) MiB answers ([0-9]+)$")]
fn refuses_body(world: &mut World, path: String, size: usize, status: u16) {
    // The server does not wait for what it does not want.
    let head = format!("Content-Length: {}\r\n", size << 20);
    world.check("POST", &path, &head, "", status);
}

#[then(regex = "^`GET (.+)` with a query that makes its URL ([0-9]+) bytes long answers ([0-9]+)$")]
fn long_url(world: &mut World, path: String, length: usize, status: u16) {
    let query = "a".repeat(length - path.len() - "?".len());
    world.check("GET", &format!("{path}?{query}"), "", "", status);
}

#[then(regex = "^that answer has the header `(.+)`$")]
fn has_header(world: &mut World, header: String) {
    let head = &world.last_response.as_ref().unwrap().head;
    assert!(head.lines().any(|line| line == header), "{head}");
}

#[then(regex = "^`GET (.+)` leads to `(.+)`$")]
fn leads_to(world: &mut World, path: String, location: String) {
    world.check("GET", &path, "", "", 308);
    has_header(world, format!("location: {location}"));
}

#[then(regex = "^([0-9]+) requests at once to `(.+)` are all answered within ([0-9]+) seconds$")]
fn at_once(world: &mut World, count: usize, path: String, seconds: u64) {
    let start = Instant::now();
    let responses = request_at_once(&world.server().address(), &path, count);
    assert!(responses.iter().all(|response| response.status == 200));
    let time = start.elapsed();
    assert!(time < Duration::from_secs(seconds), "{time:?}");
}

#[then(regex = "^([0-9]+) requests to `(.+)` are answered while one to `(.+)` calculates$")]
fn beside_a_busy_one(world: &mut World, count: usize, path: String, busy_path: String) {
    if cores() == 1 {
        // The app has only one VM.
        return;
    }
    let address = world.server().address();
    thread::scope(|scope| {
        let busy = scope.spawn(|| request(&address, "GET", &busy_path, "", b""));
        thread::sleep(Duration::from_millis(100));
        for _ in 0..count {
            assert_eq!(request(&address, "GET", &path, "", b"").status, 200);
        }
        assert!(!busy.is_finished(), "one had to wait for it");
        assert_eq!(busy.join().unwrap().status, 200);
    });
}

fn request_at_once(address: &str, path: &str, count: usize) -> Vec<Response> {
    thread::scope(|scope| {
        let requests = (0..count).map(|_| scope.spawn(|| request(address, "GET", path, "", b"")));
        let requests: Vec<_> = requests.collect();
        let responses = requests.into_iter().map(|request| request.join().unwrap());
        responses.collect()
    })
}

#[then(
    regex = "^many requests at once to `(.+)` get as many different answers as there are cores$"
)]
fn different_answers(world: &mut World, path: String) {
    /// On a busy computer, some cores may not get to it at first.
    const MOST_ROUNDS: usize = 20;

    let address = world.server().address();
    let mut answers = HashSet::new();
    for _ in 0..MOST_ROUNDS {
        let responses = request_at_once(&address, &path, 4 * cores());
        answers.extend(responses.into_iter().map(|response| response.body));
        if answers.len() >= cores() {
            break;
        }
    }
    assert_eq!(answers.len(), cores());
}

#[then(regex = "^stderr contains \"(.+)\"$")]
fn stderr_contains(world: &mut World, text: String) {
    /// It comes from another thread than the answer.
    const LONGEST_WAIT: Duration = Duration::from_secs(5);

    let start = Instant::now();
    let stderr = &world.server().stderr;
    while !stderr.lock().unwrap().contains(&text) {
        let all = stderr.lock().unwrap().clone();
        assert!(start.elapsed() < LONGEST_WAIT, "{all}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[then(regex = "^([0-9]+) seconds later stderr still has \"(.+)\" only once$")]
fn stderr_has_once(world: &mut World, seconds: u64, text: String) {
    thread::sleep(Duration::from_secs(seconds));
    let stderr = world.server().stderr.lock().unwrap().clone();
    assert_eq!(stderr.matches(&text).count(), 1, "{stderr}");
}

#[then(regex = "^as many requests as there are cores to `(.+)` answer ([0-9]+)$")]
fn all_cores_answer(world: &mut World, path: String, status: u16) {
    let responses = request_at_once(&world.server().address(), &path, cores());
    assert!(responses.iter().all(|response| response.status == status));
}

#[when(regex = "^as many requests as there are cores to `(.+)` are calculating$")]
fn all_cores_calculate(world: &mut World, path: String) {
    for _ in 0..cores() {
        let (address, path) = (world.server().address(), path.clone());
        thread::spawn(move || request(&address, "GET", &path, "", b""));
    }
    // Nothing tells that a VM has one.
    thread::sleep(Duration::from_millis(500));
}

#[then(
    regex = "^as many requests as there are cores to `(.+)` answer ([0-9]+) within ([0-9]+) seconds$"
)]
fn all_cores_answer_soon(world: &mut World, path: String, status: u16, seconds: u64) {
    let start = Instant::now();
    all_cores_answer(world, path, status);
    let time = start.elapsed();
    assert!(time < Duration::from_secs(seconds), "{time:?}");
}

/// Waits until the server has printed more than the first `length` bytes.
fn wait_for_output(world: &World, length: usize) {
    const LONGEST_WAIT: Duration = Duration::from_secs(5);

    let start = Instant::now();
    while printed(world) <= length {
        assert!(start.elapsed() < LONGEST_WAIT, "it has printed nothing");
        thread::sleep(Duration::from_millis(10));
    }
}

fn printed(world: &World) -> usize {
    world.server().stdout.lock().unwrap().len()
}

#[given("the app goes on printing")]
fn goes_on_printing(world: &mut World) {
    wait_for_output(world, printed(world));
}

#[then("the app has printed")]
fn has_printed(world: &mut World) {
    wait_for_output(world, 0);
}

#[then("the app stops printing")]
fn stops_printing(world: &mut World) {
    /// Far longer than the app takes from one line to the next.
    const QUIET: Duration = Duration::from_secs(1);
    /// Luau would stop a task that is busy without a pause after 10 seconds anyway, so this is shorter than what is left of them.
    const LONGEST_WAIT: Duration = Duration::from_secs(4);

    let start = Instant::now();
    let (mut length, mut since) = (printed(world), start);
    while since.elapsed() < QUIET {
        assert!(start.elapsed() < LONGEST_WAIT, "it goes on printing");
        thread::sleep(Duration::from_millis(10));
        if printed(world) != length {
            (length, since) = (printed(world), Instant::now());
        }
    }
}

#[then("NeoCloud reports no error")]
fn no_error(world: &mut World) {
    assert_eq!(*world.server().stderr.lock().unwrap(), "");
}

#[given(regex = "^a request to `(.+)` is under way$")]
fn under_way(world: &mut World, path: String) {
    let address = world.server().address();
    let length = printed(world);
    world.under_way = Some(thread::spawn(move || {
        request(&address, "GET", &path, "", b"")
    }));
    // The app prints once it has the request.
    wait_for_output(world, length);
}

#[then(regex = "^that request is answered ([0-9]+) with \"(.*)\"$")]
fn under_way_answered(world: &mut World, status: u16, body: String) {
    let response = world.under_way.take().expect("none was sent");
    let response = response.join().unwrap();
    assert_eq!((response.status, response.body), (status, body));
}

/// Sends 8 MiB of a body, the most that one can have, and not its end. So the server holds it.
fn send_body_without_end(address: &str, path: &str) -> TcpStream {
    const SIZE: usize = 8 << 20;

    let mut stream = open(address, "POST", path, "Transfer-Encoding: chunked\r\n");
    let mut chunk = format!("{SIZE:x}\r\n").into_bytes();
    chunk.resize(chunk.len() + SIZE, b'x');
    chunk.extend_from_slice(b"\r\n");
    // The server may refuse it while it comes.
    let _ = stream.write_all(&chunk);
    stream.set_nonblocking(true).unwrap();
    stream
}

#[when(regex = "^([0-9]+) clients send 8 MiB of a body to `(.+)` and not its end$")]
fn hold_bodies(world: &mut World, count: usize, path: String) {
    let address = world.server().address();
    let held = (0..count).map(|_| send_body_without_end(&address, &path));
    world.holding = held.collect();
}

#[then(regex = "^soon a body sent to `(.+)` is refused with \"(.+)\"$")]
fn soon_refuses_body(world: &mut World, path: String, problem: String) {
    /// Less than the 30 seconds that the server waits for the end of a body.
    const LONGEST_WAIT: Duration = Duration::from_secs(20);

    let address = world.server().address();
    let start = Instant::now();
    loop {
        for held in &mut world.holding {
            // One that was refused, because a byte of an earlier try took its room, is sent again.
            let answered = held.peek(&mut [0]);
            if !answered.is_err_and(|error| error.kind() == ErrorKind::WouldBlock) {
                *held = send_body_without_end(&address, &path);
            }
        }
        // The server may not have read all of the others yet.
        let response = request(&address, "POST", &path, "Content-Length: 1\r\n", b"x");
        if response.status == 503 {
            assert_eq!(response.body, problem);
            return;
        }
        assert!(start.elapsed() < LONGEST_WAIT, "{response:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[when(regex = "^([0-9]+) clients ask for `(.+)` and read only the start of the answer$")]
fn hold_answers(world: &mut World, count: usize, path: String) {
    let address = world.server().address();
    for _ in 0..count {
        let mut stream = open(&address, "GET", &path, "");
        let mut start = [0; 12];
        // With this the server has the whole answer, and has taken room for it.
        stream.read_exact(&mut start).unwrap();
        assert_eq!(&start, b"HTTP/1.1 200");
        world.holding.push(stream);
    }
}

#[when("those clients go away")]
fn clients_go_away(world: &mut World) {
    world.holding.clear();
}

#[then(regex = "^soon `(GET|POST) (.+)` with a body of 1 byte answers 200$")]
fn soon_takes_a_body(world: &mut World, method: String, path: String) {
    /// Less than the server holds on to a client that stays.
    const LONGEST_WAIT: Duration = Duration::from_secs(5);

    let address = world.server().address();
    let start = Instant::now();
    // The server may not have heard of it yet.
    loop {
        let response = request(&address, &method, &path, "Content-Length: 1\r\n", b"x");
        if response.status == 200 {
            return;
        }
        assert!(start.elapsed() < LONGEST_WAIT, "{response:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[then(regex = "^`GET (.+)` answers ([0-9]+) with ([0-9]+) MiB$")]
fn answers_with_much(world: &mut World, path: String, status: u16, size: usize) {
    assert_eq!(world.check("GET", &path, "", "", status).len(), size << 20);
}

#[tokio::main]
async fn main() {
    let mut options = cli::Opts::<_, _, _, cli::Empty>::parsed();
    // Cucumber would take a name in place of the filter below, and run what is not tested here.
    let name = options.re_filter.take();
    let has_name = move |other: &str| name.as_ref().is_none_or(|name| name.is_match(other));
    let run = World::cucumber()
        // Each server has a VM for each core.
        .max_concurrent_scenarios(2)
        .fail_on_skipped()
        .with_cli(options)
        .filter_run(FEATURES, move |feature, rule, scenario| {
            let rule = rule.iter().flat_map(|rule| &rule.tags);
            let tags = rule.chain(&feature.tags).chain(&scenario.tags);
            let has_tag = |tag: &str| tags.clone().any(|other| other == tag);
            let is_possible = (cfg!(unix) || !has_tag("postgresql"))
                && (cfg!(target_os = "linux") || !has_tag("linux"));
            has_tag("neocloud") && !has_tag("next") && is_possible && has_name(&scenario.name)
        });
    let result = run.await;
    assert!(!result.execution_has_failed(), "the spec is not met");
    assert!(result.passed_steps() > 0, "no scenario ran");
}
