//! Answers others, with HTTP/1.1 and WebSockets, as uWebSockets does, which is the server in Lute.

use std::{
    cell::RefCell,
    collections::{BTreeMap, TryReserveError},
    convert::Infallible,
    io, mem,
    net::{SocketAddr, TcpListener, ToSocketAddrs},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc as blocking,
    },
    time::{Duration, SystemTime},
};

use openssl::{base64, sha::sha1, ssl::SslContext};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::{
    net::TcpStream,
    sync::{mpsc, watch},
    time::{Instant, sleep_until, timeout},
};

use super::{
    add,
    buffer::Buffer,
    copy, frames,
    http::{Head, Parser, Part, Refusal},
    pairs, query, runtime, tls,
    transport::Transport,
    until_zero,
};
use crate::{
    error::Error,
    handles::next_number,
    order::{Kind, let_others_first},
    thread_bound::OnItsThread,
};

/// So many wait for the script. Then those who send more wait too.
const WAITING_EVENTS: usize = 64;
/// For a client that sends no request, or takes nothing of an answer.
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
/// The time for a request starts again after so many bytes of its body.
const BYTES_PER_TIMEOUT: usize = 160 << 10;
const LONGEST_MESSAGE: usize = 16 << 20;
/// A socket that is silent for so long gets a ping, and then has the other time to answer.
const SILENCE: Duration = Duration::from_secs(88);
const ANSWER_TO_PING: Duration = Duration::from_secs(32);
/// So much of the answers waits until all that came at once is read, as in uWebSockets.
const LONGEST_HELD: usize = 16 << 10;
/// Of the reason why a socket is closed.
const LONGEST_REASON: usize = 123;

struct Server {
    /// Nothing while a script waits for the next one.
    events: Option<mpsc::Receiver<Happened>>,
    /// Without it, the server ends.
    stop: Option<Stop>,
}

struct Stop {
    sender: watch::Sender<()>,
    /// Its other end is gone as soon as the port is free.
    port_in_use: blocking::Receiver<Infallible>,
}

thread_local! {
    static SERVERS: RefCell<BTreeMap<usize, Server>> = RefCell::default();
    /// Those with a request that has no answer yet, and those that are WebSockets.
    static CONNECTIONS: RefCell<BTreeMap<usize, Arc<Connection>>> = RefCell::default();
}

/// Who has sent a request does not wait for the answer any more. No script hears of it, as in Lute.
const GONE: &str = "gone";

struct Happened {
    connection: Arc<Connection>,
    kind: &'static str,
    content: Vec<u8>,
    code: u16,
}

struct Connection {
    number: usize,
    transport: Transport,
    commands: mpsc::UnboundedSender<Command>,
    /// The request that the script has to answer, until it reads it.
    request: Mutex<Request>,
    /// Answers to requests that came at once with something else. If that is not HTTP, these are lost.
    held: Mutex<Vec<u8>>,
    holds: AtomicBool,
    can_upgrade: AtomicBool,
    /// When the last request was handed to the script.
    handed_over: Mutex<Option<Instant>>,
    /// The answer may have been sent already, so the client can send the next request. [`Command::Answered`] comes a little later.
    is_answered: AtomicBool,
    /// Nothing more is sent or told to the script.
    is_closing: AtomicBool,
}

#[derive(Default)]
struct Request {
    head: Head,
    body: Vec<u8>,
}

enum Command {
    Answered,
    /// The script answers after it has waited for something.
    AnswersLater,
    Upgraded,
    Close(u16, Vec<u8>),
}

/// Listens, and gives the number of the server and its port. `encryption` has the four files for TLS, see [`tls::Files`], or nothing.
/// With `accepts_sockets`, some requests can become WebSockets.
///
/// # Errors
///
/// This fails if nothing can listen there, or a file cannot be used.
pub fn listen(
    host: &[u8],
    port: u16,
    shares_port: bool,
    accepts_sockets: bool,
    encryption: Vec<&[u8]>,
) -> Result<(usize, u16), Error> {
    let encryption = match encryption[..] {
        [certificate, key, passphrase, authorities] => {
            let files = [certificate, key, passphrase, authorities].map(until_zero);
            Some(tls::context(files).ok_or(Error::CannotListen)?)
        }
        _ => None,
    };
    let host = String::from_utf8_lossy(until_zero(host));
    let listener = bind(&host, port, shares_port).ok_or(Error::CannotListen)?;
    let address = listener.local_addr().map_err(|_| Error::CannotListen)?;
    let number = next_number()?;

    let runtime = runtime()?;
    let _guard = runtime.enter();
    let listener = tokio::net::TcpListener::from_std(listener).map_err(|_| Error::CannotListen)?;
    let (events, receiver) = mpsc::channel(WAITING_EVENTS);
    let (sender, stopped) = watch::channel(());
    let (holds_port, port_in_use) = blocking::channel();
    let settings = Settings {
        events,
        stopped,
        encryption,
        accepts_sockets,
    };
    runtime.spawn(accept(listener, settings, holds_port));
    let server = Server {
        events: Some(receiver),
        stop: Some(Stop {
            sender,
            port_in_use,
        }),
    };
    SERVERS.with_borrow_mut(|servers| servers.insert(number, server));
    Ok((number, address.port()))
}

/// Without `host`, anyone can reach it. IPv6 goes first.
fn bind(host: &str, port: u16, shares_port: bool) -> Option<TcpListener> {
    let mut addresses: Vec<SocketAddr> = if host.is_empty() {
        vec![([0_u16; 8], port).into(), ([0_u8; 4], port).into()]
    } else {
        (host, port).to_socket_addrs().ok()?.collect()
    };
    addresses.sort_by_key(|address| !address.is_ipv6());
    let sockets = addresses.iter().filter_map(|address| {
        let domain = Domain::for_address(*address);
        let socket = Socket::new(domain, Type::STREAM, Some(Protocol::TCP));
        Some((address, socket.ok()?))
    });
    // As in uWebSockets, only the first one for which there is a socket at all.
    let (address, socket) = sockets.take(1).next()?;
    let start = || {
        #[cfg(unix)]
        {
            socket.set_reuse_address(true)?;
            socket.set_reuse_port(shares_port)?;
        }
        #[cfg(not(unix))]
        socket.set_reuse_address(shares_port)?;
        if address.is_ipv6() {
            socket.set_only_v6(false)?;
        }
        socket.bind(&(*address).into())?;
        socket.listen(512)?;
        socket.set_nonblocking(true)
    };
    let result: io::Result<()> = start();
    result.ok().map(|()| socket.into())
}

/// Frees the port and ends all connections. `false` if the script has done that before.
pub fn close(server: usize) -> bool {
    let stop = SERVERS.with_borrow_mut(|servers| servers.get_mut(&server)?.stop.take());
    let Some(stop) = stop else {
        return false;
    };
    drop(stop.sender);
    // Nothing is ever sent, so this ends when the listener is gone.
    let _ = stop.port_in_use.recv();
    true
}

/// What happens next, with the number of the connection:
///
/// - `request`: see [`request`]. The script has to answer it.
/// - `upgrade`: the same, but it can become a WebSocket.
/// - `open`: a request has become one.
/// - `text` and `bytes`: a message with this content.
/// - `drain`: more of what the script has sent is on its way.
/// - `close`: a WebSocket is closed, with the code and the reason.
/// - `end`: the server is closed.
pub async fn next_event(server: usize) -> Result<((String, usize), (Vec<u8>, u16)), Error> {
    let _on_its_thread = OnItsThread::new();
    let take = |servers: &mut BTreeMap<_, Server>| servers.get_mut(&server)?.events.take();
    let events = SERVERS.with_borrow_mut(take);
    let mut events = events.ok_or(Error::Closed)?;
    let happened = loop {
        let Some(happened) = events.recv().await else {
            SERVERS.with_borrow_mut(|servers| servers.remove(&server));
            return Ok((("end".into(), 0), (Vec::new(), 0)));
        };
        if happened.kind != GONE {
            break happened;
        }
        CONNECTIONS.with_borrow_mut(|connections| connections.remove(&happened.connection.number));
    };
    let_others_first(Kind::Input).await;
    SERVERS.with_borrow_mut(|servers| {
        if let Some(server) = servers.get_mut(&server) {
            server.events = Some(events);
        }
    });
    let number = happened.connection.number;
    CONNECTIONS.with_borrow_mut(|connections| {
        if happened.kind == "close" {
            connections.remove(&number);
        } else {
            connections.insert(number, happened.connection);
        }
    });
    let event = (happened.kind.into(), number);
    Ok((event, (happened.content, happened.code)))
}

/// The method, the path and the body of a request, and then the names and values of the headers and of what is behind the `?`.
/// This can be read once.
#[expect(clippy::type_complexity, reason = "scripts get these as four results")]
pub fn request(
    connection: usize,
) -> Result<((Vec<u8>, Vec<u8>), (Vec<u8>, (Vec<Vec<u8>>, Vec<Vec<u8>>))), Error> {
    let connection = find(connection).ok_or(Error::Closed)?;
    let mut request = connection
        .request
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let Request { head, body } = std::mem::take(&mut *request);
    let method = until_zero(&head.method).to_ascii_uppercase();
    let start = head.target.iter().position(|&byte| byte == b'?');
    let (path, query) = head.target.split_at(start.unwrap_or(head.target.len()));
    let headers = head.headers.into_iter();
    let headers = headers.flat_map(|(name, value)| [name, value]).collect();
    Ok((
        (method, path.to_vec()),
        (body, (headers, query::read(query.to_vec()))),
    ))
}

/// For how many seconds the request of this connection has waited since it was handed to the script, or 0 if there is no such connection.
pub fn waited(connection: usize) -> f64 {
    let handed_over = find(connection).and_then(|connection| *connection.handed_over());
    handed_over.map_or(0.0, |at| at.elapsed().as_secs_f64())
}

fn find(connection: usize) -> Option<Arc<Connection>> {
    CONNECTIONS.with_borrow(|connections| connections.get(&connection).cloned())
}

/// Says that the script waits for something before it answers.
pub fn answer_later(connection: usize) {
    if let Some(connection) = find(connection) {
        connection.tell(Command::AnswersLater);
    }
}

/// Sends the answer to a request. `headers` has each name with its value behind it. Nothing happens if the client has gone.
pub fn respond(connection: usize, status: &[u8], headers: Vec<&[u8]>, body: &[u8]) {
    let taken = CONNECTIONS.with_borrow_mut(|connections| connections.remove(&connection));
    let Some(connection) = taken else { return };
    connection.is_answered.store(true, Ordering::Release);
    match head_of_answer(status, &headers, body.len()) {
        Ok(head) => connection.write_answer(&[&head, body]),
        Err(_) => connection.transport.close(),
    }
    connection.tell(Command::Answered);
}

fn head_of_answer(
    status: &[u8],
    headers: &[&[u8]],
    size: usize,
) -> Result<Vec<u8>, TryReserveError> {
    let mut head = Vec::new();
    for part in [b"HTTP/1.1 ", status, b"\r\n"] {
        add(&mut head, part)?;
    }
    for (name, value) in pairs(headers) {
        write_header(&mut head, until_zero(name), until_zero(value))?;
    }
    write_marks(&mut head)?;
    write_header(&mut head, b"Content-Length", size.to_string().as_bytes())?;
    add(&mut head, b"\r\n")?;
    Ok(head)
}

fn write_header(head: &mut Vec<u8>, name: &[u8], value: &[u8]) -> Result<(), TryReserveError> {
    let mut parts = [name, b": ", value, b"\r\n"].into_iter();
    parts.try_for_each(|part| add(head, part))
}

fn write_marks(head: &mut Vec<u8>) -> Result<(), TryReserveError> {
    let now = httpdate::fmt_http_date(SystemTime::now());
    write_header(head, b"Date", now.as_bytes())?;
    write_header(head, b"uWebSockets", b"20")
}

/// Makes a WebSocket of a request, which has no answer then. `false` if it cannot become one, or has.
pub fn upgrade(connection: usize) -> bool {
    let Some(connection) = find(connection) else {
        return false;
    };
    let can_upgrade = connection.can_upgrade.swap(false, Ordering::Relaxed);
    if can_upgrade {
        connection.tell(Command::Upgraded);
    }
    can_upgrade
}

fn answer_to_upgrade(head: &Head) -> Result<Vec<u8>, TryReserveError> {
    let key = [
        head.header("sec-websocket-key"),
        b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11",
    ];
    let accept = base64::encode_block(&sha1(&key.concat()));
    let mut response =
        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            .to_vec();
    write_header(&mut response, b"Sec-WebSocket-Accept", accept.as_bytes())?;
    let protocols = head.header("sec-websocket-protocol");
    if !protocols.is_empty() {
        let mut protocols = protocols.split(|&byte| byte == b',');
        let first = protocols.next().unwrap_or_default();
        write_header(&mut response, b"Sec-WebSocket-Protocol", first)?;
    }
    write_marks(&mut response)?;
    add(&mut response, b"\r\n")?;
    Ok(response)
}

/// Sends a message. Gives its size, or 1 if that is 0. It is -1 if some of it has to wait, and 0 if it is not sent, because the socket is
/// closed, too much waits already or there is no memory for it.
pub fn send(connection: usize, message: &[u8], is_text: bool) -> i32 {
    let Some(connection) = find(connection) else {
        return 0;
    };
    let is_closing = connection.is_closing.load(Ordering::Relaxed);
    if is_closing || !connection.transport.has_room() {
        return 0;
    }
    let kind = if is_text {
        frames::TEXT
    } else {
        frames::BINARY
    };
    match connection.write_frame(kind, message) {
        Ok(0) => i32::try_from(message.len()).unwrap_or(i32::MAX).max(1),
        Ok(_) => -1,
        Err(_) => 0,
    }
}

/// Whether nothing can be sent to it any more.
pub fn is_socket_closed(connection: usize) -> bool {
    let connection = find(connection);
    connection.is_none_or(|connection| connection.is_closing.load(Ordering::Relaxed))
}

/// Closes a WebSocket. Nothing happens if it is closed.
pub fn close_socket(connection: usize, code: u16, reason: &[u8]) {
    if let Some(connection) = find(connection)
        && connection.start_to_close(code, reason)
    {
        connection.tell(Command::Close(code, copy(reason).unwrap_or_default()));
    }
}

impl Connection {
    fn handed_over(&self) -> MutexGuard<'_, Option<Instant>> {
        self.handed_over
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn held(&self) -> MutexGuard<'_, Vec<u8>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Without memory for it, the connection is closed.
    fn write_answer(&self, parts: &[&[u8]]) {
        let mut held = self.held();
        if parts.iter().any(|part| add(&mut held, part).is_err()) {
            *held = Vec::new();
            self.transport.close();
            return;
        }
        if !self.holds.load(Ordering::Relaxed) || held.len() > LONGEST_HELD {
            let _ = self.transport.write(&mem::take(&mut *held));
        }
    }

    fn release(&self) {
        let held = mem::take(&mut *self.held());
        if !held.is_empty() {
            let _ = self.transport.write(&held);
        }
    }

    fn tell(&self, command: Command) {
        // If nothing listens, the client has gone.
        let _ = self.commands.send(command);
    }

    /// How much waits then. Without memory for it, the connection is closed or gets nothing.
    fn write_frame(&self, kind: u8, content: &[u8]) -> Result<usize, TryReserveError> {
        self.transport.write(&frames::whole(kind, content, None)?)
    }

    /// `false` if somebody else has started.
    fn start_to_close(&self, code: u16, reason: &[u8]) -> bool {
        let is_first = !self.is_closing.swap(true, Ordering::Relaxed);
        if is_first {
            let mut content = Vec::new();
            if !matches!(code, 0 | 1005 | 1006) {
                content.extend(code.to_be_bytes());
                content.extend(&reason[..reason.len().min(LONGEST_REASON)]);
            }
            let _ = self.write_frame(frames::CLOSE, &content);
            self.transport.end();
        }
        is_first
    }
}

#[derive(Clone)]
struct Settings {
    events: mpsc::Sender<Happened>,
    stopped: watch::Receiver<()>,
    encryption: Option<SslContext>,
    accepts_sockets: bool,
}

async fn accept(
    listener: tokio::net::TcpListener,
    mut settings: Settings,
    holds_port: blocking::Sender<Infallible>,
) {
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            _ = settings.stopped.changed() => break,
        };
        match accepted {
            Ok((stream, _)) => {
                tokio::spawn(serve(stream, settings.clone()));
            }
            // One has gone already, or there are too many open files.
            Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
        }
    }
    drop(listener);
    drop(holds_port);
}

async fn serve(stream: TcpStream, mut settings: Settings) {
    let _ = stream.set_nodelay(true);
    let Ok(number) = next_number() else { return };
    let Ok(transport) = Transport::new(stream, settings.encryption.as_ref()) else {
        return;
    };
    let (commands, receiver) = mpsc::unbounded_channel();
    let connection = Arc::new(Connection {
        number,
        transport,
        commands,
        request: Mutex::default(),
        held: Mutex::default(),
        holds: AtomicBool::new(false),
        can_upgrade: AtomicBool::new(false),
        handed_over: Mutex::default(),
        is_answered: AtomicBool::new(false),
        is_closing: AtomicBool::new(false),
    });
    let mut client = Client {
        connection: connection.clone(),
        commands: receiver,
        events: settings.events.clone(),
        parser: Parser::default(),
        is_socket: false,
        end: None,
        has_told_open: false,
        has_told_end: false,
        waits_for_answer: false,
        ends: false,
        accepts_sockets: settings.accepts_sockets,
    };
    tokio::select! {
        () = client.run() => {}
        _ = settings.stopped.changed() => {}
    }
    let was_closing = connection.is_closing.swap(true, Ordering::Relaxed);
    connection.transport.close();
    if client.is_socket {
        // Also a socket that is over by now is a new one for the script, as in Lute.
        if !client.has_told_open {
            client.tell_open().await;
        }
        client.tell_end(was_closing).await;
    } else if client.waits_for_answer {
        client.tell(GONE, Vec::new(), 0).await;
    }
}

/// The code of a socket that was not closed in the way it should be.
const ABNORMAL: u16 = 1006;

struct Client {
    connection: Arc<Connection>,
    commands: mpsc::UnboundedReceiver<Command>,
    events: mpsc::Sender<Happened>,
    parser: Parser,
    is_socket: bool,
    /// The code and the reason with which the socket has ended.
    end: Option<(u16, Vec<u8>)>,
    has_told_open: bool,
    has_told_end: bool,
    /// The script has the request and has not answered.
    waits_for_answer: bool,
    /// After the last request that has come.
    ends: bool,
    accepts_sockets: bool,
}

/// The connection is over.
struct Over;

impl From<io::Error> for Over {
    fn from(_: io::Error) -> Self {
        Self
    }
}

impl Client {
    async fn tell(&self, kind: &'static str, content: Vec<u8>, code: u16) {
        let happened = Happened {
            connection: self.connection.clone(),
            kind,
            content,
            code,
        };
        // If the script has gone, `stopped` ends this too.
        let _ = self.events.send(happened).await;
    }

    /// The script hears of the end of each socket once, also if the server is closed in the middle of that.
    async fn tell_end(&mut self, was_closing: bool) {
        if self.has_told_end {
            return;
        }
        while self.end.is_none() && was_closing {
            // The script has just closed it.
            match self.commands.recv().await {
                Some(Command::Close(code, reason)) => self.end = Some((code, reason)),
                Some(_) => {}
                None => break,
            }
        }
        let (code, reason) = self.end.clone().unwrap_or((ABNORMAL, Vec::new()));
        self.tell("close", reason, code).await;
        self.has_told_end = true;
    }

    async fn tell_open(&mut self) {
        self.tell("open", Vec::new(), 0).await;
        self.has_told_open = true;
    }

    async fn run(&mut self) {
        while let Ok(head) = self.answer_one().await {
            if let Some(head) = head {
                self.connection.release();
                match answer_to_upgrade(&head) {
                    Ok(answer) => _ = self.connection.transport.write(&answer),
                    Err(_) => self.connection.transport.close(),
                }
                self.tell_open().await;
                self.run_socket().await;
                return;
            }
        }
    }

    /// Reads a request and waits until it is answered. Gives its head if it becomes a WebSocket.
    async fn answer_one(&mut self) -> Result<Option<Head>, Over> {
        let mut deadline = Instant::now() + HTTP_TIMEOUT;
        let Part::Head(head) = self.read_part(&mut deadline).await? else {
            return Err(Over);
        };
        // Whatever it is, if it has five letters.
        self.ends = false;
        let is_last = head.header("connection").len() == 5;
        if head.header("expect") == b"100-continue" {
            self.connection
                .write_answer(&[b"HTTP/1.1 100 Continue\r\n\r\n"]);
        }
        let has_key = head.header("sec-websocket-key").len() == 24;
        let is_upgrade = self.accepts_sockets && head.method == b"GET" && has_key;
        let mut body = Vec::new();
        if !is_upgrade {
            deadline = Instant::now() + HTTP_TIMEOUT;
            if let Part::Body(all) = self.read_part(&mut deadline).await? {
                body = all;
            }
        }
        let kind = if is_upgrade { "upgrade" } else { "request" };
        let upgrades = self.ask_script(kind, head.clone(), body).await?;
        if upgrades {
            return Ok(Some(head));
        }
        if is_upgrade {
            deadline = Instant::now() + HTTP_TIMEOUT;
            self.read_part(&mut deadline).await?;
        }
        self.flush().await?;
        self.ends = is_last;
        Ok(None)
    }

    async fn read_part(&mut self, deadline: &mut Instant) -> Result<Part, Over> {
        let mut come = 0;
        loop {
            match self.parser.next() {
                Ok(Some(part)) => return Ok(part),
                Ok(None) => {
                    self.connection.release();
                    self.flush().await?;
                    if self.ends {
                        return Err(Over);
                    }
                }
                Err(refusal) => return Err(self.refuse(&refusal).await),
            }
            let transport = &self.connection.transport;
            let read = tokio::select! {
                read = transport.read(&mut self.parser.input) => read?,
                () = sleep_until(*deadline) => return Err(Over),
            };
            match read {
                Some(0) => return Err(Over),
                Some(more) => come += more,
                None => {}
            }
            if come >= BYTES_PER_TIMEOUT {
                come = 0;
                *deadline = Instant::now() + HTTP_TIMEOUT;
            }
        }
    }

    async fn refuse(&self, refusal: &Refusal) -> Over {
        self.connection.held().clear();
        let transport = &self.connection.transport;
        let _ = transport.write(refusal.response().as_bytes());
        let _ = self.flush().await;
        Over
    }

    /// Nothing may come before the answer.
    async fn check_silence(&mut self) -> Result<(), Over> {
        if self.connection.is_answered.load(Ordering::Acquire) {
            return Ok(());
        }
        match self.parser.next() {
            Ok(None) => Ok(()),
            Ok(Some(_)) => Err(Over),
            Err(refusal) => Err(self.refuse(&refusal).await),
        }
    }

    /// Whether the request becomes a WebSocket. Otherwise it is answered.
    async fn ask_script(
        &mut self,
        kind: &'static str,
        head: Head,
        body: Vec<u8>,
    ) -> Result<bool, Over> {
        let connection = self.connection.clone();
        *connection
            .request
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Request { head, body };
        let can_upgrade = kind == "upgrade";
        connection.can_upgrade.store(can_upgrade, Ordering::Relaxed);
        connection.is_answered.store(false, Ordering::Relaxed);
        let has_more = !self.parser.input.is_empty();
        connection.holds.store(has_more, Ordering::Relaxed);
        self.waits_for_answer = true;
        // Before the queue, which can be full.
        *connection.handed_over() = Some(Instant::now());
        self.tell(kind, Vec::new(), 0).await;
        let mut is_later = false;
        loop {
            // Until the script says that it waits, no other request is read, as it is about to answer.
            let command = tokio::select! {
                command = self.commands.recv() => command,
                read = connection.transport.read(&mut self.parser.input), if is_later => {
                    if read? == Some(0) {
                        return Err(Over);
                    }
                    self.check_silence().await?;
                    continue;
                }
            };
            match command {
                Some(Command::Answered) => {
                    self.waits_for_answer = false;
                    return Ok(false);
                }
                Some(Command::Upgraded) => {
                    self.waits_for_answer = false;
                    // From here on, the script has to hear of its end.
                    self.is_socket = true;
                    return Ok(true);
                }
                Some(Command::AnswersLater) => {
                    is_later = true;
                    self.check_silence().await?;
                    connection.release();
                }
                Some(Command::Close(..)) => {}
                None => return Err(Over),
            }
        }
    }

    /// Until all is sent.
    async fn flush(&self) -> Result<(), Over> {
        let transport = &self.connection.transport;
        while transport.waiting() > 0 {
            let sent = timeout(HTTP_TIMEOUT, transport.send_more()).await;
            sent.map_err(|_| Over)??;
        }
        Ok(())
    }

    async fn run_socket(&mut self) {
        match self.read_messages().await {
            End::Closed(code, reason) => {
                self.end = Some((code, reason));
                self.tell_end(true).await;
                self.wait_for_end().await;
            }
            End::Lost(reason) => {
                let was_closing = self.connection.is_closing.swap(true, Ordering::Relaxed);
                if !was_closing {
                    self.connection.transport.close();
                    self.end = Some((ABNORMAL, reason.into()));
                }
                self.tell_end(was_closing).await;
            }
        }
    }

    /// Lets the other side read all, until it ends too.
    async fn wait_for_end(&self) {
        let transport = &self.connection.transport;
        let mut rest = Buffer::default();
        while let Ok(Ok(None | Some(1..))) =
            timeout(ANSWER_TO_PING, transport.read(&mut rest)).await
        {
            rest.clear();
        }
    }

    async fn read_messages(&mut self) -> End {
        let connection = self.connection.clone();
        let transport = &connection.transport;
        // As in uWebSockets, what came at once with the handshake is lost.
        self.parser.input.clear();
        let mut input = Buffer::default();
        let mut messages = Messages::default();
        let mut has_pinged = false;
        let mut deadline = Instant::now() + SILENCE;
        loop {
            loop {
                match messages.next(&mut input) {
                    Ok(None) => break,
                    Ok(Some((frames::PING, content))) => {
                        if transport.has_room() {
                            let _ = connection.write_frame(frames::PONG, &content);
                        }
                    }
                    Ok(Some((frames::TEXT, content))) => self.tell("text", content, 0).await,
                    Ok(Some((frames::BINARY, content))) => self.tell("bytes", content, 0).await,
                    Ok(Some((frames::CLOSE, content))) => {
                        let (code, reason) = reason_to_close(&content);
                        if connection.start_to_close(code, reason) {
                            return End::Closed(code, reason.into());
                        }
                        // The script has closed it at the same time, which is the next command.
                        break;
                    }
                    Ok(Some(_)) => {}
                    Err(problem) => return End::Lost(problem),
                }
            }
            tokio::select! {
                biased;
                command = self.commands.recv() => match command {
                    Some(Command::Close(code, reason)) => return End::Closed(code, reason),
                    Some(_) => {}
                    None => return End::Lost(""),
                },
                read = transport.read(&mut input) => {
                    match read {
                        Ok(Some(0)) => return End::Lost("Received TCP FIN before WebSocket close frame"),
                        Ok(Some(_)) => {}
                        Ok(None) => self.tell("drain", Vec::new(), 0).await,
                        Err(_) => return End::Lost(""),
                    }
                    has_pinged = false;
                    deadline = Instant::now() + SILENCE;
                }
                () = sleep_until(deadline) => {
                    if has_pinged {
                        return End::Lost("WebSocket timed out from inactivity");
                    }
                    has_pinged = true;
                    deadline = Instant::now() + ANSWER_TO_PING;
                    let _ = connection.write_frame(frames::PING, &[]);
                }
            }
        }
    }
}

enum End {
    /// Either side has closed the socket.
    Closed(u16, Vec<u8>),
    Lost(&'static str),
}

fn reason_to_close(content: &[u8]) -> (u16, &[u8]) {
    const NO_CODE: u16 = 1005;

    match frames::read_close(content) {
        None => (NO_CODE, b""),
        Some((code @ (1000..=1003 | 1007..=1011 | 4000..=4999), reason))
            if str::from_utf8(reason).is_ok() =>
        {
            (code, reason)
        }
        Some(_) => (ABNORMAL, b"Received invalid close payload"),
    }
}

/// Puts messages together from their frames.
#[derive(Default)]
struct Messages {
    /// What the message that is not complete has so far, and what it is.
    message: Option<(u8, Vec<u8>)>,
}

impl Messages {
    /// The next message with its kind, or nothing if more has to come first.
    fn next(&mut self, input: &mut Buffer) -> Result<Option<(u8, Vec<u8>)>, &'static str> {
        const INVALID_FRAME: &str = "Received invalid WebSocket frame";
        const SIZE_OF_MASK: usize = 4;

        loop {
            // The shortest head has the mask too. A client has to have one, but this is not checked.
            let head = if input.len() < 2 + SIZE_OF_MASK {
                None
            } else {
                frames::read_head(input)
            };
            let Some(head) = head else {
                return Ok(None);
            };
            let is_control = head.kind > frames::BINARY;
            let is_known = matches!(head.kind, 0..=frames::BINARY | frames::CLOSE..=frames::PONG);
            let is_wrong_control = is_control && (!head.is_last || head.size > 125);
            let continues = head.kind == frames::CONTINUATION;
            if head.has_reserved_bits
                || !is_known
                || is_wrong_control
                || (!is_control && continues != self.message.is_some())
            {
                return Err(INVALID_FRAME);
            }
            let before = match &self.message {
                Some((_, content)) if continues => content.len(),
                _ => 0,
            };
            if head.size > (LONGEST_MESSAGE - before) as u64 {
                return Err("Received too big message");
            }
            let start = head.size_of_head + SIZE_OF_MASK;
            let end = start + head.size as usize;
            let Some(content) = input.get(start..end) else {
                return Ok(None);
            };
            let Ok(mut content) = copy(content) else {
                return Err("Received too big message");
            };
            let mask = input[head.size_of_head..].first_chunk().copied();
            frames::apply_mask(&mut content, mask.unwrap_or_default());
            input.take(end);
            if is_control {
                return Ok(Some((head.kind, content)));
            }
            let (_, message) = self.message.get_or_insert((head.kind, Vec::new()));
            if add(message, &content).is_err() {
                return Err("Received too big message");
            }
            if head.is_last
                && let Some((kind, content)) = self.message.take()
            {
                if kind == frames::TEXT && str::from_utf8(&content).is_err() {
                    return Err("Received invalid UTF-8");
                }
                return Ok(Some((kind, content)));
            }
        }
    }
}
