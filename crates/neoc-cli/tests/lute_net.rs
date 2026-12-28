//! Compares `@lute/net` with the real Lute 1.0.0, byte by byte. The files are in `tests/lute-1.0.0`:
//!
//! - `net-*.luau` run on neoc, and did on Lute.
//! - `net-*-requests.txt` and `net-*-answers.txt` have what this test sends, a line for each case: `name => part | part`. After each part it
//!   waits a little. `{20:a}` is 20 times `a`. Parts such as `<end>` are explained at [`send`].
//! - `net-*-expected.txt` is what Lute did. Only this writes these files, with the path of Lute 1.0.0 in `LUTE`:
//!   `LUTE=/path/to/lute cargo test -p neoc-cli --test lute_net`
//! - `net-*-differences.txt` has the lines that differ on neoc, with the reasons.

use std::{
    collections::{BTreeMap, HashMap},
    env, fs,
    io::{ErrorKind, Read, Write},
    iter,
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU16, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use socket2::{Domain, SockRef, Socket, Type};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/lute-1.0.0");
/// Between two parts.
const PAUSE: Duration = Duration::from_millis(50);
/// Without anything from the other side for so long, nothing more comes.
const SILENCE: Duration = Duration::from_millis(500);
/// Some clients wait until the server ends the connection.
const PATIENCE: Duration = Duration::from_secs(2);
const TOO_LONG: Duration = Duration::from_secs(40);
const AT_ONCE: usize = 12;

#[test]
fn a_server_answers_as_in_lute() {
    let port = free_port();
    let mut server = program("net-server", port).spawn().unwrap();
    let results = for_each_case("net-server-requests", |_, parts| {
        let (answer, end) = ask(port, &parts);
        vec![format!("{end} {}", escaped(&without_date(&answer)))]
    });
    let _ = server.kill();
    server.wait().unwrap();
    compare("net-server", &results);
}

#[test]
fn a_websocket_of_a_server_does_what_it_does_in_lute() {
    let results = for_each_case("net-server-sockets-requests", |_, parts| {
        let port = free_port();
        let server = piped(program("net-server-sockets", port));
        let (answer, end) = ask(port, &parts);
        let answer = format!("{end} {}", escaped(&without_date(&answer)));
        iter::once(answer).chain(finish(server)).collect()
    });
    compare("net-server-sockets", &results);
}

#[test]
fn a_client_takes_answers_as_in_lute() {
    let (port, _) = answer_with("net-client-answers");
    compare("net-client", &finish(piped(program("net-client", port))));
}

#[test]
fn a_websocket_of_a_client_does_what_it_does_in_lute() {
    let (port, handshakes) = answer_with("net-client-sockets-answers");
    let mut lines = finish(piped(program("net-client-sockets", port)));
    let mut handshakes = handshakes.lock().unwrap().clone();
    handshakes.sort();
    lines.extend(handshakes);
    compare("net-client-sockets", &lines);
}

/// Runs a script of its own with these permissions. `PORT` in it is a free port.
fn run(allowed: &str, script: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let script = script.replace("PORT", &free_port().to_string());
    fs::write(dir.path().join("main.luau"), script).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["--allow", allowed, "main.luau"]);
    neoc.env_remove("NEOC_ALLOW").current_dir(dir.path());
    without_proxy(&mut neoc);
    finish(piped(neoc))
}

/// Lute gives the same.
#[test]
fn scripts_can_choose_a_proxy() {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    thread::spawn(move || {
        for socket in proxy.incoming() {
            let mut socket = socket.unwrap();
            let _ = socket.read(&mut [0; 1024]);
            let answer = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nproxy";
            send(&mut socket, answer).unwrap();
        }
    });
    // Nobody but the proxy knows this address.
    let script = "local net, env = require('@lute/net'), require('@lute/process').env
        for _, name in { 'http_proxy', 'WS_PROXY', 'all_proxy', 'ALL_PROXY', 'NO_PROXY' } do env[name] = nil end
        local function asks_proxy(ask, url)
            local ok, problem = pcall(ask, url)
            return ok or not string.find(problem, 'Could not resolve')
        end
        for _, name in { 'http_proxy', 'HTTP_PROXY', 'ALL_PROXY', 'ws_proxy', 'WS_PROXY' } do
            env[name] = 'ADDRESS'
            for _, exceptions in { 'other', '*' } do
                env.no_proxy = exceptions
                local http = asks_proxy(net.client.request, 'http://pears.invalid/')
                print(name, exceptions, http, asks_proxy(net.client.websocket, 'ws://pears.invalid/'))
            end
            env[name] = nil
        end";
    let lines = run(
        "@lute/net,@lute/process",
        &script.replace("ADDRESS", &address),
    );
    let expected = [
        "http_proxy\tother\ttrue\ttrue",
        "http_proxy\t*\tfalse\tfalse",
        "HTTP_PROXY\tother\tfalse\tfalse",
        "HTTP_PROXY\t*\tfalse\tfalse",
        "ALL_PROXY\tother\ttrue\ttrue",
        "ALL_PROXY\t*\tfalse\tfalse",
        "ws_proxy\tother\tfalse\tfalse",
        "ws_proxy\t*\tfalse\tfalse",
        "WS_PROXY\tother\tfalse\ttrue",
        "WS_PROXY\t*\tfalse\tfalse",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_request_starts_while_the_script_is_busy() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let asked = thread::spawn(move || {
        let _ = server.accept().unwrap();
        Instant::now()
    });
    let script = format!(
        "require('@lute/task').spawn(pcall, require('@lute/net').client.request, 'http://127.0.0.1:{port}/')
        local start = os.clock()
        while os.clock() < start + 1 do end"
    );
    assert_eq!(run("@lute/net,@lute/task", &script), [""; 0]);
    assert!(asked.join().unwrap().elapsed() > Duration::from_millis(500));
}

/// The next request can be there before the server's own thread hears that the last one is answered.
#[test]
fn a_fast_client_loses_no_request() {
    const REQUESTS: usize = 3000;

    let port = free_port();
    let dir = tempfile::tempdir().unwrap();
    let script = format!(
        "local task, count = require('@lute/task'), 0
        local server
        server = require('@lute/net').server.serve({{ port = {port}, handler = function()
            task.wait()
            count += 1
            if count == {REQUESTS} then task.delay(0.1, server.close) end
            return 'pears'
        end }})"
    );
    fs::write(dir.path().join("main.luau"), script).unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", "main.luau"]).current_dir(dir.path());
    let neoc = piped(neoc);

    let mut socket = connected(port);
    socket.set_nodelay(true).unwrap();
    for request in 0..REQUESTS {
        send(&mut socket, "GET / HTTP/1.1\r\nHost: pears\r\n\r\n").unwrap();
        let mut answer = Vec::new();
        while !answer.ends_with(b"pears") {
            let mut part = [0; 1024];
            let size = socket.read(&mut part).unwrap();
            assert!(size > 0, "after {request} requests");
            answer.extend(&part[..size]);
        }
    }
    finish(neoc);
}

/// These are one more than usually go on at once, and each needs another one. Lute hangs at four.
#[test]
fn a_server_can_ask_itself_many_times_at_once() {
    let lines = run(
        "@lute/net,@lute/task",
        "local net, task = require('@lute/net'), require('@lute/task')
        local server = net.server.serve({ port = PORT, handler = function(request)
            if request.path == '/pears' then return 'pears' end
            return net.client.request('http://127.0.0.1:PORT/pears').body
        end })
        local count = 0
        for _ = 1, 65 do
            task.spawn(function()
                assert(net.client.request('http://127.0.0.1:PORT/').body == 'pears')
                count += 1
                if count == 65 then server.close() print(count) end
            end)
        end",
    );
    assert_eq!(lines, ["65"]);
}

/// Its pings are not answered while it does not read, or the answers would fill the memory.
#[test]
fn who_only_sends_pings_gets_few_answers() {
    const PINGS: usize = 200_000;

    let script = "local net = require('@lute/net')
        local server
        server = net.server.serve({ port = PORT, websocket = { close = function() server.close() end } })";
    let port = free_port();
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        script.replace("PORT", &port.to_string()),
    )
    .unwrap();
    let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
    neoc.args(["-A", "main.luau"]).current_dir(dir.path());
    let neoc = piped(neoc);

    let mut socket = connected(port);
    send(&mut socket, "<socket />").unwrap();
    assert!(socket.read(&mut [0; 1024]).unwrap() > 0);
    // Each has 125 bytes, and zeros as its mask.
    let mut ping = vec![0x89, 0x80 | 125];
    ping.resize(2 + 4 + 125, 0);
    let pings = ping.repeat(1000);
    for _ in 0..PINGS / 1000 {
        socket.write_all(&pings).unwrap();
    }
    socket.shutdown(Shutdown::Write).unwrap();
    let mut answers = Vec::new();
    let _ = socket.read_to_end(&mut answers);
    // The system has some more in its own memory.
    assert!(answers.len() < PINGS * 125 / 2, "{}", answers.len());
    finish(neoc);
}

/// Servers can end a connection without that answer.
#[test]
fn a_ping_gets_its_answer_behind_a_long_message() {
    const SIZE: usize = 16 << 20;

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let answers = thread::spawn(move || {
        let (mut socket, _) = server.accept().unwrap();
        assert!(socket.read(&mut [0; 1024]).unwrap() > 0);
        send(&mut socket, "<socket>").unwrap();
        // The message has begun, and its rest waits.
        socket.read_exact(&mut [0; 1]).unwrap();
        thread::sleep(PAUSE);
        socket.write_all(b"\x89\x01p").unwrap();
        thread::sleep(PAUSE);
        // The heads of the message and of the answer, each with its mask, and the content.
        let mut rest = vec![0; 9 + 4 + SIZE + 2 + 4 + 1];
        socket.set_read_timeout(Some(TOO_LONG)).unwrap();
        socket.read_exact(&mut rest).unwrap();
        socket.write_all(b"\x88\x02\x03\xe8").unwrap();
        rest[9 + 4 + SIZE..][..2].to_vec()
    });
    let script = format!(
        "local socket
        socket = require('@lute/net').client.websocket('ws://127.0.0.1:{port}/', {{}})
        socket:send(string.rep('a', {SIZE}))"
    );
    assert_eq!(run("@lute/net", &script), [""; 0]);
    assert_eq!(answers.join().unwrap(), [0x8a, 0x81]);
}

/// The callbacks belong to the socket. Lute prints the same.
#[test]
fn a_socket_is_there_even_if_nobody_waits_for_it() {
    let lines = run(
        "@lute/net,@lute/task",
        "local net, task = require('@lute/net'), require('@lute/task')
        local server = net.server.serve({ port = PORT, websocket = { open = function(socket) socket:send('pears') end } })
        local waiting = task.spawn(net.client.websocket, 'ws://127.0.0.1:PORT/', {
            onopen = function() print('open') end,
            onmessage = function(message) print(message) server.close() end,
            onclose = function(code) print(code) end,
        })
        print(coroutine.close(waiting))",
    );
    assert_eq!(lines, ["true", "open", "pears", "1006"]);
}

/// Lute prints the same.
#[test]
fn a_socket_hears_of_its_end_once_also_when_the_server_ends() {
    let lines = run(
        "@lute/net,@lute/task",
        "local net, task = require('@lute/net'), require('@lute/task')
        for _ = 1, 20 do
            local server
            server = net.server.serve({ port = PORT, websocket = {
                open = function(socket) socket:close(4000, 'bye') server.close() end,
                close = function(_, code, reason) print(code, reason) end,
            } })
            pcall(net.client.websocket, 'ws://127.0.0.1:PORT/', {})
            task.wait(0.02)
        end",
    );
    assert_eq!(lines, ["4000\tbye"; 20]);
}

/// More sockets than events that can wait, and a script that is busy. Lute prints the same.
#[test]
fn each_socket_opens_before_it_closes_also_when_the_server_ends() {
    let lines = run(
        "@lute/net,@lute/task",
        "local net, task = require('@lute/net'), require('@lute/task')
        for _ = 1, 5 do
            local server
            local opened, closed = 0, 0
            server = net.server.serve({ port = PORT, websocket = {
                open = function(socket)
                    assert(socket)
                    opened += 1
                    if opened == 20 then
                        local start = os.clock()
                        while os.clock() - start < 0.05 do end
                        server.close()
                    end
                end,
                close = function(socket) assert(socket) closed += 1 end,
            } })
            for _ = 1, 200 do
                task.spawn(pcall, net.client.websocket, 'ws://127.0.0.1:PORT/', {})
            end
            task.wait(0.4)
            print(opened >= 20, opened == closed)
        end",
    );
    assert_eq!(lines, ["true\ttrue"; 5]);
}

/// Lute crashes.
#[test]
fn an_answer_that_cannot_be_read_is_an_error_for_the_client() {
    let lines = run(
        "@lute/net",
        "local net = require('@lute/net')
        local answer = setmetatable({}, { __index = function() error('no pears', 0) end })
        local server = net.server.serve({ port = PORT, handler = function() return answer end })
        local response = net.client.request('http://127.0.0.1:PORT/')
        print(response.status, response.body)
        server.close()",
    );
    assert_eq!(lines, ["500\tServer error: no pears"]);
}

#[test]
fn each_half_of_the_network_has_its_own_permission() {
    let script =
        "for _, name in { 'client', 'server' } do print((pcall(require, `@lute/net/{name}`))) end
        print(pcall(function() return type(require('@rust/lute').net_client) end))";
    let of_client = run("@lute/net/client", script);
    assert_eq!(of_client, ["true", "false", "true\ttable"]);
    let of_server = run("@lute/net/server", script);
    assert_eq!(of_server[..2], ["false", "true"]);
    assert!(of_server[2].starts_with("false\t"), "{of_server:?}");

    // Reading files does not bring the network.
    let of_files = run(
        "@lute/fs",
        "local fs = require('@rust/lute').fs
        print((pcall(fs.request_file, 'http://127.0.0.1:PORT', 'GET', '', {})))
        print(pcall(fs.connect_file, 'ws://127.0.0.1:PORT', {}))",
    );
    assert_eq!(of_files, ["false", "false\tthis is no address of a file"]);
}

fn lute() -> Option<PathBuf> {
    env::var_os("LUTE").map(PathBuf::from)
}

/// One of the scripts, which gets a port.
fn program(script: &str, port: u16) -> Command {
    let mut command = match lute() {
        Some(lute) => Command::new(lute),
        None => {
            let mut neoc = Command::new(env!("CARGO_BIN_EXE_neoc"));
            neoc.arg("-A").env_remove("NEOC_ALLOW");
            neoc
        }
    };
    command.args([format!("{script}.luau"), port.to_string()]);
    command.current_dir(DIR).stdin(Stdio::null());
    without_proxy(&mut command);
    command
}

fn without_proxy(command: &mut Command) {
    command.env("no_proxy", "*").env_remove("NO_PROXY");
}

fn piped(mut command: Command) -> Child {
    let command = command.stdout(Stdio::piped()).stderr(Stdio::piped());
    command.spawn().unwrap()
}

/// What it prints, then its errors.
fn finish(mut program: Child) -> Vec<String> {
    let start = Instant::now();
    let output = [
        read_all(program.stdout.take()),
        read_all(program.stderr.take()),
    ];
    let mut is_running = true;
    while is_running && start.elapsed() < TOO_LONG {
        thread::sleep(Duration::from_millis(5));
        is_running = program.try_wait().unwrap().is_none();
    }
    if is_running {
        program.kill().unwrap();
        program.wait().unwrap();
        // How much of its output has come by now differs.
        return vec!["does not end".to_owned()];
    }
    let [printed, errors] = output.map(|output| output.join().unwrap());
    let errors = errors.lines().map(|line| format!("error: {line}"));
    printed.lines().map(str::to_owned).chain(errors).collect()
}

fn read_all(source: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut output = Vec::new();
        source.unwrap().read_to_end(&mut output).unwrap();
        String::from_utf8_lossy(&output).into_owned()
    })
}

/// Each one only once, as several servers can share a port, and then one gets what is for the other. And none that the system gives to a client in between.
/// This must not listen: a program that another thread starts at that moment has it for a while too, and would get the client.
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(10_000);

    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        let socket = Socket::new(Domain::IPV4, Type::STREAM, None).unwrap();
        // Or else the server could not have it before that program lets go of it.
        socket.set_reuse_address(true).unwrap();
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        if socket.bind(&address.into()).is_ok() {
            return port;
        }
    }
}

fn read(file: &str) -> String {
    fs::read_to_string(Path::new(DIR).join(file)).unwrap()
}

fn cases(file: &str) -> Vec<(String, Vec<String>)> {
    let text = read(&format!("{file}.txt"));
    let cases = text.lines().map(|line| {
        let (name, parts) = line.split_once(" => ").unwrap();
        let parts = parts.split(" | ").filter(|part| !part.is_empty());
        (name.to_owned(), parts.map(str::to_owned).collect())
    });
    cases.collect()
}

/// The lines of all cases in their order, each with the name in front.
fn for_each_case(
    file: &str,
    action: impl Fn(&str, Vec<String>) -> Vec<String> + Sync,
) -> Vec<String> {
    let cases: Vec<_> = cases(file).into_iter().enumerate().collect();
    let count = cases.len();
    let cases = Mutex::new(cases.into_iter());
    let results = Mutex::new(BTreeMap::new());
    thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                loop {
                    let next = cases.lock().unwrap().next();
                    let Some((place, (name, parts))) = next else {
                        break;
                    };
                    let lines = action(&name, parts).into_iter();
                    let lines = lines
                        .map(|line| format!("{name} => {line}"))
                        .collect::<Vec<_>>();
                    results.lock().unwrap().insert(place, lines);
                }
            });
        }
    });
    let results = results.into_inner().unwrap();
    assert_eq!(results.len(), count);
    results.into_values().flatten().collect()
}

/// Waits until a server is there.
fn connected(port: u16) -> TcpStream {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let start = Instant::now();
    loop {
        match TcpStream::connect(address) {
            Ok(stream) => return stream,
            Err(error) => assert!(start.elapsed() < TOO_LONG, "{error}"),
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// What a server answers, and whether the connection is `open` after that.
fn ask(port: u16, parts: &[String]) -> (Vec<u8>, &'static str) {
    let mut stream = connected(port);
    let mut answer = Vec::new();
    for part in parts {
        // It may have closed the connection already.
        if send(&mut stream, part).is_err() || part == "<reset>" {
            return (answer, "closed");
        }
        if part.starts_with("<socket ") {
            // As in Lute, what comes before the server is ready for it is lost.
            stream.set_read_timeout(Some(TOO_LONG)).unwrap();
            let mut byte = [0];
            while !answer.ends_with(b"\r\n\r\n")
                && stream.read(&mut byte).is_ok_and(|size| size > 0)
            {
                answer.push(byte[0]);
            }
        }
        if parts.len() > 1 {
            read_until(&mut stream, &mut answer, PAUSE);
        }
    }
    let end = read_until(&mut stream, &mut answer, SILENCE);
    (answer, end)
}

fn read_until(stream: &mut TcpStream, answer: &mut Vec<u8>, silence: Duration) -> &'static str {
    let mut buffer = vec![0; 1 << 16];
    stream.set_read_timeout(Some(silence)).unwrap();
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return "closed",
            Ok(size) => answer.extend(&buffer[..size]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return "open";
            }
            Err(_) => return "closed",
        }
    }
}

/// Sends a part. Some are something else:
///
/// - `<wait>`: nothing.
/// - `<end>`: this side sends nothing more.
/// - `<reset>`: the connection breaks.
/// - `<socket /path>`: a request for a WebSocket.
/// - `<socket>`: the answer that makes one.
/// - `<headers 9>`: so many headers.
fn send(stream: &mut TcpStream, part: &str) -> std::io::Result<()> {
    let special = part
        .strip_prefix('<')
        .and_then(|part| part.strip_suffix('>'));
    let bytes = match special {
        Some("wait") => return Ok(()),
        Some("end") => return stream.shutdown(Shutdown::Write),
        Some("reset") => return SockRef::from(&*stream).set_linger(Some(Duration::ZERO)),
        Some("socket") => {
            b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n"
                .to_vec()
        }
        Some(request) if request.starts_with("socket /") => {
            let path = &request["socket ".len()..];
            format!(
                "GET {path} HTTP/1.1\r\nHost: a\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
            )
            .into()
        }
        Some(request) if request.starts_with("headers ") => {
            let count = request["headers ".len()..].parse().unwrap();
            let headers = (0..count).map(|number: u32| format!("H{number}: {number}\r\n"));
            headers.collect::<String>().into()
        }
        _ => unescaped(part),
    };
    stream.write_all(&bytes)
}

/// A server that has an answer for each path. `<echo>` in it is what has come. Gives its port, and what asks for WebSockets.
fn answer_with(file: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let answers: HashMap<_, _> = cases(file).into_iter().collect();
    let answers = Arc::new(answers);
    let handshakes = Arc::new(Mutex::new(Vec::new()));
    let given = handshakes.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (answers, handshakes) = (answers.clone(), handshakes.clone());
            thread::spawn(move || {
                let mut stream = stream.unwrap();
                let _ = stream.set_read_timeout(Some(PATIENCE));
                // Until the other side has gone.
                let _ = answer(&mut stream, port, &answers, &handshakes);
            });
        }
    });
    (port, given)
}

fn answer(
    stream: &mut TcpStream,
    port: u16,
    answers: &HashMap<String, Vec<String>>,
    handshakes: &Mutex<Vec<String>>,
) -> std::io::Result<()> {
    let mut count = 0;
    loop {
        count += 1;
        let (head, body) = read_request(stream)?;
        let shown = head.replace(&port.to_string(), "PORT");
        let target = head.split(' ').nth(1).unwrap_or_default();
        let path = target.split('?').next().unwrap_or_default();
        let is_socket = head.contains("Upgrade: ");
        if is_socket {
            let lines = shown.split("\r\n").map(|line| match line.split_once(": ") {
                // Of 16 random bytes.
                Some(("Sec-WebSocket-Key", key)) if key.len() == 24 => "Sec-WebSocket-Key: KEY",
                _ => line,
            });
            let handshake = lines.collect::<Vec<_>>().join(" | ");
            handshakes
                .lock()
                .unwrap()
                .push(format!("{target} came => {handshake}"));
        }
        let Some(parts) = answers.get(path) else {
            return Ok(());
        };
        let mut has_ended = false;
        for part in parts {
            if part == "<echo>" {
                let shown = &body[..body.len().min(3000)];
                let echo = [
                    format!("#{count} ").as_bytes(),
                    shown_head(&head).as_bytes(),
                    shown,
                ]
                .concat();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", echo.len());
                stream.write_all(&[head.as_bytes(), &echo].concat())?;
                continue;
            }
            send(stream, &part.replace("PORT", &port.to_string()))?;
            has_ended |= matches!(part.as_str(), "<end>" | "<reset>");
            if parts.len() > 1 {
                thread::sleep(PAUSE);
            }
        }
        if parts.last().is_some_and(|part| part == "<reset>") {
            return Ok(());
        }
        if is_socket || has_ended {
            // The other side ends this.
            std::io::copy(stream, &mut std::io::sink())?;
            return Ok(());
        }
    }
}

fn shown_head(head: &str) -> String {
    format!("{head}\r\n\r\n")
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<(String, Vec<u8>)> {
    let mut input = Vec::new();
    let mut byte = [0];
    while !input.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        input.push(byte[0]);
    }
    input.truncate(input.len() - 4);
    let head = String::from_utf8_lossy(&input).into_owned();
    if head.contains("100-continue") {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let length = head
        .split("\r\n")
        .find_map(|line| line.strip_prefix("Content-Length: "));
    let mut body = vec![0; length.and_then(|length| length.parse().ok()).unwrap_or(0)];
    stream.read_exact(&mut body)?;
    Ok((head, body))
}

fn without_date(answer: &[u8]) -> Vec<u8> {
    let mut rest = answer;
    let mut kept = Vec::new();
    while let Some(place) = rest.windows(8).position(|bytes| bytes == b"\r\nDate: ") {
        let end = place + 8;
        kept.extend(&rest[..end]);
        kept.push(b'X');
        let line = rest[end..].iter().position(|&byte| byte == b'\r');
        rest = &rest[end + line.unwrap_or(rest.len() - end)..];
    }
    kept.extend(rest);
    kept
}

/// Puts it on one line. Many times the same byte is `{count:byte}`.
fn escaped(bytes: &[u8]) -> String {
    let mut text = String::new();
    for run in bytes.chunk_by(|a, b| a == b) {
        let byte = match run[0] {
            b'\r' => "\\r".to_owned(),
            b'\n' => "\\n".to_owned(),
            b'\t' => "\\t".to_owned(),
            b'\\' => "\\\\".to_owned(),
            byte @ (b' '..=b'z' | b'}' | b'~') => char::from(byte).to_string(),
            byte => format!("\\x{byte:02x}"),
        };
        if run.len() > 20 {
            text.push_str(&format!("{{{}:{byte}}}", run.len()));
        } else {
            text.push_str(&byte.repeat(run.len()));
        }
    }
    text
}

fn unescaped(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let repeated = rest
            .strip_prefix('{')
            .map(|rest| rest.split_once(':').unwrap());
        let (count, after) = match repeated {
            Some((count, after)) => (count.parse().unwrap(), after),
            None => (1, rest),
        };
        let (byte, after) = match after.strip_prefix('\\') {
            None => (after.as_bytes()[0], &after[1..]),
            Some(after) => match after.as_bytes()[0] {
                b'r' => (b'\r', &after[1..]),
                b'n' => (b'\n', &after[1..]),
                b't' => (b'\t', &after[1..]),
                b'x' => (u8::from_str_radix(&after[1..3], 16).unwrap(), &after[3..]),
                byte => (byte, &after[1..]),
            },
        };
        bytes.extend(iter::repeat_n(byte, count));
        rest = if repeated.is_some() {
            after.strip_prefix('}').unwrap()
        } else {
            after
        };
    }
    bytes
}

/// Compares with what Lute did, or writes that if this was Lute.
fn compare(name: &str, lines: &[String]) {
    let expected = format!("{name}-expected.txt");
    if lute().is_some() {
        fs::write(Path::new(DIR).join(expected), lines.join("\n") + "\n").unwrap();
        return;
    }
    let differences = read(&format!("{name}-differences.txt"));
    let differences = differences
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    // Both lines of each, Lute's first.
    let differences: Vec<_> = differences.collect();
    let mut differences: HashMap<_, _> =
        differences.chunks(2).map(|two| (two[0], two[1])).collect();
    let expected = read(&expected);
    let mut wrong = Vec::new();
    for (line, in_lute) in lines.iter().zip(expected.lines()) {
        let wanted = differences.remove(in_lute).unwrap_or(in_lute);
        if line != wanted {
            wrong.push(format!("Lute: {in_lute}\nneoc: {line}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    assert_eq!(lines.len(), expected.lines().count());
    assert!(differences.is_empty(), "not printed: {differences:?}");
}
