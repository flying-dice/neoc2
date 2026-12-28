//! WebSockets to others. libcurl connects, also through a proxy, and encrypts. What goes over the connection is written here, as the crate
//! of libcurl has no WebSockets, and gives what happens in the way of Lute's libcurl.

use std::{
    cell::RefCell,
    collections::{BTreeMap, TryReserveError},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use curl::easy::Easy2;
use openssl::base64;
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::timeout,
};

use super::{
    add,
    address::Address,
    buffer::Buffer,
    client::{
        Problem, Request, header_line, in_background, owned, prepare, refuse_file, start_of,
        trust_system, url_text,
    },
    copy, frames, proxy,
    transport::{CurlSocket, Sockets, Transport},
};
use crate::{MAX_TEXT_SIZE, error::Error, handles::next_number};

/// So many wait for the script. Then the other side has to wait too.
const WAITING_EVENTS: usize = 64;
/// As in libcurl.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(300);
/// The code of a socket that was not closed in the way it should be.
const ABNORMAL: u16 = 1006;
const FAILED: &str = "failed";

struct Socket {
    start: Option<std::pin::Pin<Box<dyn Future<Output = ()> + Send>>>,
    /// Once there is one.
    connection: Arc<OnceLock<Arc<Connection>>>,
    /// Nothing while a script waits for the next one.
    events: Option<mpsc::Receiver<Happened>>,
}

struct Connection {
    /// Nothing if it only looks like one, see [`connect`].
    transport: Option<Transport>,
    is_closed: AtomicBool,
    closed_by_script: AtomicBool,
    has_closed: Notify,
    cannot_send: Notify,
}

type Attempt = oneshot::Receiver<Result<(), Error>>;
type Happened = (&'static str, (Vec<u8>, u16));

thread_local! {
    static SOCKETS: RefCell<BTreeMap<usize, Socket>> = RefCell::default();
    /// Whether each is connected, until somebody asks. By then it can have ended.
    static ATTEMPTS: RefCell<BTreeMap<usize, Attempt>> = RefCell::default();
}

/// Starts to connect, and gives the number of the socket. `headers` has each name with its value behind it. [`wait_for_connection`] says how that ends, but as
/// in Lute, the socket is there and has events whether anybody waits for that or not.
///
/// As in Lute, an address that is not one of WebSockets is asked like any other. If there is an answer, the socket fails right after that.
pub fn connect(url: &[u8], headers: Vec<&[u8]>) -> Result<usize, Error> {
    refuse_file(url)?;
    connect_any(url, &headers)
}

pub(crate) fn connect_any(url: &[u8], headers: &[&[u8]]) -> Result<usize, Error> {
    let (url, headers) = (start_of(url).to_vec(), owned(headers));
    let number = next_number()?;
    let (sender, events) = mpsc::channel(WAITING_EVENTS);
    let (tell, is_connected) = oneshot::channel();
    let connection = Arc::<OnceLock<_>>::default();
    let own_connection = connection.clone();
    let start = Box::pin(async move {
        let opened = tokio::select! {
            opened = timeout(CONNECT_TIMEOUT, open(url, headers)) => opened,
            // The script has gone.
            () = sender.closed() => return,
        };
        let (transport, input, other) =
            match opened.unwrap_or_else(|_| Err(refused("Timeout was reached"))) {
                Ok(Opened::WebSocket(transport, input)) => (Some(transport), input, None),
                Ok(Opened::Other(socket)) => (None, Buffer::default(), socket),
                Err(error) => {
                    let _ = tell.send(Err(error));
                    let _ = sender.send((FAILED, (Vec::new(), 0))).await;
                    return;
                }
            };
        let connection = connection.get_or_init(|| {
            Arc::new(Connection {
                transport,
                is_closed: AtomicBool::new(false),
                closed_by_script: AtomicBool::new(false),
                has_closed: Notify::new(),
                cannot_send: Notify::new(),
            })
        });
        let _ = tell.send(Ok(()));
        let _ = sender.send(("open", (Vec::new(), 0))).await;
        run(connection.clone(), input, other, sender).await;
    });
    let socket = Socket {
        start: Some(start),
        connection: own_connection,
        events: Some(events),
    };
    SOCKETS.with_borrow_mut(|sockets| sockets.insert(number, socket));
    ATTEMPTS.with_borrow_mut(|attempts| attempts.insert(number, is_connected));
    Ok(number)
}

/// Waits until the socket is connected. This can be asked once.
///
/// # Errors
///
/// This fails if there is no connection or the server refuses.
pub async fn wait_for_connection(socket: usize) -> Result<(), Error> {
    let attempt = ATTEMPTS.with_borrow_mut(|attempts| attempts.remove(&socket));
    if let Some(start) = SOCKETS.with_borrow_mut(|sockets| sockets.get_mut(&socket)?.start.take()) {
        tokio::spawn(start);
    }
    attempt
        .ok_or(Error::Closed)?
        .await
        .unwrap_or(Err(Error::Closed))
}

fn refused(reason: &str) -> Error {
    Error::Network(format!("websocket connect failed: {reason}"))
}

/// What happens next:
///
/// - `open`: the socket is connected. This comes first.
/// - `failed`: it could not be connected. Nothing comes after it.
/// - `text` and `bytes`: a message with this content.
/// - `error`: the connection has failed, with the reason. `close` comes after it.
/// - `close`: the socket is closed, with the code and the reason. Nothing comes after it.
pub async fn next_event(socket: usize) -> Result<(String, (Vec<u8>, u16)), Error> {
    let take = |sockets: &mut BTreeMap<_, Socket>| sockets.get_mut(&socket)?.events.take();
    let events = SOCKETS.with_borrow_mut(take);
    let mut events = events.ok_or(Error::Closed)?;
    if let Some(start) = SOCKETS.with_borrow_mut(|sockets| sockets.get_mut(&socket)?.start.take()) {
        tokio::spawn(start);
    }
    let (kind, content) = loop {
        let happened = events.recv().await;
        let (kind, content) = happened.unwrap_or(("close", (Vec::new(), ABNORMAL)));
        // A socket gives no more messages once the script has closed it.
        if !matches!(kind, "text" | "bytes") || !was_closed_by_script(socket) {
            break (kind, content);
        }
    };
    SOCKETS.with_borrow_mut(|sockets| {
        if matches!(kind, "close" | FAILED) {
            sockets.remove(&socket);
        } else if let Some(socket) = sockets.get_mut(&socket) {
            socket.events = Some(events);
        }
    });
    Ok((kind.into(), content))
}

fn was_closed_by_script(socket: usize) -> bool {
    SOCKETS.with_borrow(|sockets| {
        let connection = sockets
            .get(&socket)
            .and_then(|socket| socket.connection.get());
        connection.is_some_and(|connection| connection.closed_by_script.load(Ordering::Relaxed))
    })
}

/// Sends a message, or as much of it as the other side takes now. The rest goes later. `false` if the socket is closed.
pub fn send(socket: usize, message: &[u8], is_text: bool) -> Result<bool, Error> {
    let Some(connection) = find(socket) else {
        return Ok(false);
    };
    let kind = if is_text {
        frames::TEXT
    } else {
        frames::BINARY
    };
    connection.write_frame(kind, message)?;
    Ok(true)
}

/// Whether nothing can be sent any more.
pub fn is_closed(socket: usize) -> bool {
    find(socket).is_none()
}

/// Closes it. What the other side has not taken yet is lost, as in Lute. Nothing happens if it is closed.
pub fn close(socket: usize) -> Result<(), Error> {
    if let Some(connection) = find(socket)
        && !connection.is_closed.swap(true, Ordering::Relaxed)
    {
        connection.write_frame(frames::CLOSE, &[])?;
        connection.end();
        connection.closed_by_script.store(true, Ordering::Relaxed);
        connection.has_closed.notify_one();
    }
    Ok(())
}

fn find(socket: usize) -> Option<Arc<Connection>> {
    let find = |sockets: &BTreeMap<_, Socket>| sockets.get(&socket)?.connection.get().cloned();
    let connection = SOCKETS.with_borrow(find)?;
    let is_closed = connection.is_closed.load(Ordering::Relaxed);
    (!is_closed).then_some(connection)
}

impl Connection {
    fn write_frame(&self, kind: u8, content: &[u8]) -> Result<(), Error> {
        let mut mask = [0; 4];
        getrandom::fill(&mut mask).map_err(Error::Random)?;
        let frame = frames::whole(kind, content, Some(mask)).map_err(no_memory)?;
        match &self.transport {
            Some(transport) => {
                transport.write(&frame).map_err(no_memory)?;
            }
            None if kind != frames::CLOSE => self.cannot_send.notify_one(),
            None => {}
        }
        Ok(())
    }

    fn end(&self) {
        if let Some(transport) = &self.transport {
            transport.close();
        }
    }
}

fn no_memory(_: TryReserveError) -> Error {
    Error::NotEnoughMemory
}

enum Opened {
    /// With what the server has sent already.
    WebSocket(Transport, Buffer),
    /// This cannot be used. It fails when anything comes, or at once if the server has ended the connection.
    Other(Option<CurlSocket>),
}

async fn open(url: Vec<u8>, headers: Vec<(Vec<u8>, Vec<u8>)>) -> Result<Opened, Error> {
    /// libcurl's limit.
    const LONGEST_REQUEST: usize = 1 << 20;

    let address = Address::new(&url);
    let (scheme, usual_port) = if address.has_scheme("ws") {
        ("ws", 80)
    } else if address.has_scheme("wss") {
        ("wss", 443)
    } else {
        return Ok(Opened::Other(Some(ask_anyway(url, headers).await?)));
    };
    let handshake = handshake(&address, usual_port, &headers)?;
    let rest = url_text(&url).split_off(scheme.len());
    let http = if scheme == "ws" { "http" } else { "https" };
    let connecting = in_background(move |is_unwanted| {
        let mut easy = Easy2::new(Sockets::new(is_unwanted));
        easy.progress(true)?;
        easy.url(&(http.to_owned() + &rest))?;
        trust_system(&mut easy)?;
        proxy::set(&mut easy, scheme)?;
        easy.connect_only(true)?;
        easy.http_proxy_tunnel(true)?;
        easy.perform()?;
        Ok(easy)
    });
    let easy = connecting
        .await?
        .map_err(|error: curl::Error| refused(error.description()))?;
    let socket = CurlSocket::new(easy).ok_or_else(no_socket)?;
    let transport = Transport::of_curl(socket);
    if handshake.len() >= LONGEST_REQUEST {
        return Err(refused("A value or data field grew larger than allowed"));
    }
    transport.write(&handshake).map_err(no_memory)?;
    let input = read_answer(&transport).await?;
    Ok(input.map_or(Opened::Other(None), |input| {
        Opened::WebSocket(transport, input)
    }))
}

/// Asks for an address that is not one of WebSockets.
async fn ask_anyway(url: Vec<u8>, headers: Vec<(Vec<u8>, Vec<u8>)>) -> Result<CurlSocket, Error> {
    let mut request = Request {
        url,
        method: b"GET".to_vec(),
        body: Vec::new(),
        headers,
    };
    let asking = in_background(move |is_unwanted| {
        let mut easy = Easy2::new(Sockets::new(is_unwanted));
        prepare(&mut easy, &mut request)?;
        easy.perform()?;
        Ok(easy)
    });
    let mut easy = asking
        .await?
        .map_err(|problem: Problem| refused(problem.short()))?;
    // This only works if libcurl still has the connection.
    let is_connected = easy
        .connect_only(true)
        .and_then(|()| easy.send(b""))
        .is_ok();
    let socket = is_connected.then(|| CurlSocket::new(easy)).flatten();
    socket.ok_or_else(no_socket)
}

fn no_socket() -> Error {
    Error::Network("failed to get websocket socket".into())
}

/// What asks for a WebSocket, with everything in the order that Lute has.
fn handshake(
    address: &Address,
    usual_port: u16,
    headers: &[(Vec<u8>, Vec<u8>)],
) -> Result<Vec<u8>, Error> {
    let mut key = [0; 16];
    getrandom::fill(&mut key).map_err(Error::Random)?;
    let key = base64::encode_block(&key);
    let given = |name: &str| {
        let mut headers = headers.iter();
        let given = headers.find(|(other, _)| other.eq_ignore_ascii_case(name.as_bytes()));
        given.map(|(_, value)| value.as_slice())
    };

    let mut lines = vec![[b"GET ", address.target().as_slice(), b" HTTP/1.1"].concat()];
    let mut add = |name: &str, value: &[u8]| lines.push(header_line(name.as_bytes(), value));
    let host = address.host(usual_port);
    add("Host", given("Host").unwrap_or(&host));
    if let Some(user) = address.user()
        && given("Authorization").is_none()
    {
        add(
            "Authorization",
            format!("Basic {}", base64::encode_block(&user)).as_bytes(),
        );
    }
    let usual = [
        ("Accept", "*/*"),
        ("Upgrade", "websocket"),
        ("Connection", "Upgrade"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", &key),
    ];
    for (name, value) in usual {
        // libcurl sends the others twice.
        let is_replaced = matches!(name, "Accept" | "Upgrade") && given(name).is_some();
        if !is_replaced {
            add(name, value.as_bytes());
        }
    }
    for (name, value) in headers {
        let line = header_line(name, value);
        let is_empty = value.trim_ascii().is_empty();
        if !is_empty && !name.eq_ignore_ascii_case(b"Host") {
            lines.push(line);
        }
    }
    lines.extend([Vec::new(), Vec::new()]);
    // libcurl sends a body then, with nothing in it.
    let encoding = given("Transfer-Encoding").unwrap_or_default();
    if encoding.trim_ascii().eq_ignore_ascii_case(b"chunked") {
        lines.pop();
        lines.extend([b"0".to_vec(), Vec::new(), Vec::new()]);
    }
    Ok(lines.join(&b"\r\n"[..]))
}

/// Where the empty line ends that is behind a head. As for libcurl, a line can end with only a `\n`.
pub(super) fn end_of_head(input: &[u8]) -> Option<usize> {
    let mut end = 0;
    for line in input.split_inclusive(|&byte| byte == b'\n') {
        end += line.len();
        if matches!(line, b"\n" | b"\r\n") {
            return Some(end);
        }
    }
    None
}

/// Gives what comes behind the head of the answer, or nothing if the server just ends the connection.
async fn read_answer(transport: &Transport) -> Result<Option<Buffer>, Error> {
    const LONGEST_HEAD: usize = 300 << 10;

    let mut input = Buffer::default();
    loop {
        let start = input.first_chunk::<5>();
        if start.is_some_and(|start| start != b"HTTP/") {
            return Err(refused("Unsupported protocol"));
        }
        if let Some(end) = end_of_head(&input) {
            let status = input.split(|&byte| byte == b' ').nth(1).unwrap_or_default();
            let status = status.get(..3).unwrap_or_default().to_vec();
            input.take(end);
            match status.as_slice() {
                b"101" => return Ok(Some(input)),
                // Another answer comes.
                [b'1', ..] => continue,
                _ => return Err(refused("HTTP response code said error")),
            }
        }
        if input.len() > LONGEST_HEAD {
            return Err(refused("Failure when receiving data from the peer"));
        }
        match transport.read(&mut input).await {
            Ok(Some(0)) => return Ok(None),
            Ok(_) => {}
            Err(_) => return Err(refused("Failure when receiving data from the peer")),
        }
    }
}

async fn run(
    connection: Arc<Connection>,
    input: Buffer,
    other: Option<CurlSocket>,
    events: mpsc::Sender<Happened>,
) {
    const CANNOT_SEND: &str = "websocket send failed: Failed sending data to the peer";

    let ended = match &connection.transport {
        Some(transport) => tokio::select! {
            biased;
            () = connection.has_closed.notified() => Ok((1000, Vec::new())),
            // Nobody waits for more once the script has gone.
            () = events.closed() => Ok((1000, Vec::new())),
            ended = read_messages(&connection, transport, input, &events) => ended,
        },
        None => tokio::select! {
            biased;
            () = connection.cannot_send.notified() => Err(CANNOT_SEND),
            () = connection.has_closed.notified() => Ok((1000, Vec::new())),
            () = events.closed() => Ok((1000, Vec::new())),
            () = wait_for_anything(other) => Err("A libcurl function was given a bad argument"),
        },
    };
    let is_first = !connection.is_closed.swap(true, Ordering::Relaxed);
    let (code, reason) = match ended {
        // Closed by the script at the same time.
        _ if !is_first && ended != Err(CANNOT_SEND) => (1000, Vec::new()),
        Ok(closed) => {
            // If this fails, the connection is over anyway.
            let _ = connection.write_frame(frames::CLOSE, &[]);
            closed
        }
        Err(problem) => {
            let _ = events.send(("error", (problem.into(), 0))).await;
            (ABNORMAL, Vec::new())
        }
    };
    connection.end();
    let _ = events.send(("close", (reason, code))).await;
}

async fn wait_for_anything(socket: Option<CurlSocket>) {
    if let Some(socket) = socket {
        let _ = socket.socket.readable().await;
    }
}

/// Until the socket is closed, with the code and the reason, or until it fails.
async fn read_messages(
    connection: &Connection,
    transport: &Transport,
    mut input: Buffer,
    events: &mpsc::Sender<Happened>,
) -> Result<(u16, Vec<u8>), &'static str> {
    const NO_CODE: u16 = 1000;
    const NO_FRAME: &str = "Failure when receiving data from the peer";

    let mut message = None;
    // The last one that came without room for an answer, for example behind a long message of the script. It gets its answer later.
    let mut ping = None;
    loop {
        while let Some((is_last, kind, content)) = take_frame(&mut input).map_err(|()| NO_FRAME)? {
            match kind {
                frames::PING if transport.has_room() => connection
                    .write_frame(frames::PONG, &content)
                    .map_err(|_| NO_FRAME)?,
                frames::PING => ping = Some(content),
                frames::PONG => {}
                frames::CLOSE => {
                    let closed = frames::read_close(&content);
                    let (code, reason) = closed.unwrap_or((NO_CODE, b""));
                    return Ok((code, reason.to_vec()));
                }
                _ => {
                    let (first, all): &mut (u8, Vec<u8>) = match &mut message {
                        Some(message) => message,
                        None if kind == frames::CONTINUATION => return Err(NO_FRAME),
                        None => message.insert((kind, Vec::new())),
                    };
                    // Lute takes another beginning for a continuation.
                    if kind != frames::CONTINUATION && kind != *first {
                        return Err("websocket received mixed message types");
                    }
                    let is_too_long = all.len() + content.len() > MAX_TEXT_SIZE;
                    if is_too_long || add(all, &content).is_err() {
                        return Err("Out of memory");
                    }
                    if is_last && let Some((kind, content)) = message.take() {
                        let kind = if kind == frames::TEXT {
                            "text"
                        } else {
                            "bytes"
                        };
                        let _ = events.send((kind, (content, 0))).await;
                    }
                }
            }
        }
        if transport.has_room()
            && let Some(content) = ping.take()
        {
            let answer = connection.write_frame(frames::PONG, &content);
            answer.map_err(|_| NO_FRAME)?;
        }
        match transport.read(&mut input).await {
            Ok(Some(0)) => return Err("Server returned nothing (no headers, no data)"),
            Ok(_) => {}
            Err(_) => return Err("bad file descriptor"),
        }
    }
}

/// Whether it is the last of its message, its kind and its content. Nothing if more has to come first.
fn take_frame(input: &mut Buffer) -> Result<Option<(bool, u8, Vec<u8>)>, ()> {
    let Some(head) = frames::read_head(input) else {
        return Ok(None);
    };
    let is_control = head.kind >= frames::CLOSE;
    let is_known = matches!(head.kind, 0..=frames::BINARY | frames::CLOSE..=frames::PONG);
    let is_too_long = head.size > MAX_TEXT_SIZE as u64;
    if head.has_reserved_bits
        || head.is_masked
        || !is_known
        || is_too_long
        || (is_control && !head.is_last)
    {
        return Err(());
    }
    let end = head.size_of_head + head.size as usize;
    let Some(content) = input.get(head.size_of_head..end) else {
        return Ok(None);
    };
    let content = copy(content).map_err(|_| ())?;
    input.take(end);
    Ok(Some((head.is_last, head.kind, content)))
}
