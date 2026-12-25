//! Answers others.

use std::{
    cell::RefCell,
    convert::Infallible,
    io,
    net::{SocketAddr, TcpListener, ToSocketAddrs},
    rc::Rc,
    sync::Arc,
};

use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::{
        CONNECTION, CONTENT_LENGTH, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY,
        SEC_WEBSOCKET_PROTOCOL, TRANSFER_ENCODING, UPGRADE,
    },
    http::{HeaderName, HeaderValue},
    server::conn::http1,
    service::service_fn,
    upgrade::OnUpgrade,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use rustls::ServerConfig;
use socket2::{Domain, Socket as RawSocket, Type};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{Mutex, mpsc, oneshot, watch},
    task::JoinSet,
};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{handshake::derive_accept_key, protocol::Role},
};

use super::{
    failed, pairs, runtime,
    socket::{self, Event, Socket, SocketEvent},
    tls,
};
use crate::{
    MAX_TEXT_SIZE,
    error::Error,
    handles::{Handles, new_handle},
};

/// So many wait for the script. Then those who send more wait too.
pub(super) const WAITING_EVENTS: usize = 64;

struct Server {
    events: Rc<Mutex<mpsc::Receiver<ServerEvent>>>,
    /// Without it, the server ends.
    stop: Option<Stop>,
}

struct Stop {
    _sender: watch::Sender<()>,
    /// Its other end is gone as soon as the port is free.
    port_in_use: std::sync::mpsc::Receiver<Infallible>,
}

thread_local! {
    static SERVERS: RefCell<Handles<Server>> = const { RefCell::new(Handles::new()) };
    /// Those that no server has yet.
    static ENCRYPTIONS: RefCell<Handles<Arc<ServerConfig>>> = const { RefCell::new(Handles::new()) };
    /// The requests that a script has not answered yet.
    static REQUESTS: RefCell<Handles<Pending>> = const { RefCell::new(Handles::new()) };
}

struct Pending {
    answer: oneshot::Sender<Answer>,
    can_upgrade: bool,
}

enum Answer {
    Response(Response<Full<Bytes>>),
    Upgrade,
}

enum ServerEvent {
    Request {
        /// The method, the path and the query, and then the headers, with each value behind its name.
        texts: Vec<Vec<u8>>,
        body: Bytes,
        pending: Pending,
    },
    Open(usize, Socket),
    Socket(SocketEvent),
}

impl From<SocketEvent> for ServerEvent {
    fn from(event: SocketEvent) -> Self {
        Self::Socket(event)
    }
}

/// Gives a handle to what [`serve`] needs to encrypt, from the paths of files in PEM: the certificate, its private key, for
/// which there can be a passphrase, and the certificates that vouch for clients.
///
/// It is apart from `serve` because it reads files, for which a script can lack the permission.
pub fn read_encryption(
    certificate: &[u8],
    key: &[u8],
    passphrase: Option<&[u8]>,
    authority: Option<&[u8]>,
) -> Result<usize, Error> {
    let files = tls::Files {
        certificate,
        key,
        passphrase,
        authority,
    };
    let config = Arc::new(files.config()?);
    let handle = new_handle()?;
    ENCRYPTIONS.with_borrow_mut(|encryptions| encryptions.keep(handle, config));
    Ok(handle)
}

/// Starts a server, and gives its handle for [`next_event`] and its port, which the system chooses for port 0. Only with
/// `has_sockets` can a request become a WebSocket.
///
/// `encryption` is a handle from [`read_encryption`], which cannot be used again.
pub fn serve(
    host: &str,
    port: u16,
    can_share_port: bool,
    has_sockets: bool,
    encryption: Option<usize>,
) -> Result<(usize, u16), Error> {
    let encryption = encryption.map(|handle| {
        let config = ENCRYPTIONS.with_borrow_mut(|encryptions| encryptions.remove(handle));
        config.ok_or(Error::Closed)
    });
    let encryption = encryption.transpose()?;
    let handle = new_handle()?;
    let failed = |error| Error::Listening(port, error);
    let listener = listen(host, port, can_share_port).map_err(failed)?;
    let real_port = listener.local_addr().map_err(failed)?.port();
    let runtime = runtime()?;
    let listener = {
        let _inside = runtime.enter();
        tokio::net::TcpListener::from_std(listener).map_err(failed)?
    };
    let (events, receiver) = mpsc::channel(WAITING_EVENTS);
    let (stop, stopped) = watch::channel(());
    let connections = Connections {
        events,
        has_sockets,
        stopped,
    };
    let (is_listening, port_in_use) = std::sync::mpsc::channel();
    runtime.spawn(accept(listener, is_listening, encryption, connections));
    let server = Server {
        events: Rc::new(Mutex::new(receiver)),
        stop: Some(Stop {
            _sender: stop,
            port_in_use,
        }),
    };
    SERVERS.with_borrow_mut(|servers| servers.keep(handle, server));
    Ok((handle, real_port))
}

/// The first address of the host that works.
fn listen(host: &str, port: u16, can_share_port: bool) -> io::Result<TcpListener> {
    let mut problem = io::ErrorKind::AddrNotAvailable.into();
    for address in (host, port).to_socket_addrs()? {
        match listen_at(address, can_share_port) {
            Ok(listener) => return Ok(listener),
            Err(error) => problem = error,
        }
    }
    Err(problem)
}

fn listen_at(address: SocketAddr, can_share_port: bool) -> io::Result<TcpListener> {
    /// How many connections the system keeps until they are accepted. It may have a limit of its own.
    const BACKLOG: i32 = 1024;

    let socket = RawSocket::new(Domain::for_address(address), Type::STREAM, None)?;
    // On Unix, only this lets a server start again right after it has ended. On Windows it means what is meant below.
    if cfg!(unix) || can_share_port {
        socket.set_reuse_address(true)?;
    }
    #[cfg(unix)]
    if can_share_port {
        socket.set_reuse_port(true)?;
    }
    socket.bind(&address.into())?;
    socket.listen(BACKLOG)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

/// Waits for what happens to a server next. Without anything left to come after [`close`], this is `end`.
///
/// It is a `request` with its number for [`respond`], with a body, and with these texts: the method, the path, the query with
/// its `?`, and the headers, each name with its value behind it. It is `open` for a new WebSocket. Or it is one of the events
/// that [`client::next_event`](super::client::next_event) has too.
pub async fn next_event(server: usize) -> Result<Event, Error> {
    let events =
        SERVERS.with_borrow(|servers| servers.get(server).map(|server| server.events.clone()));
    let events = events.ok_or(Error::Disconnected)?;
    let event = events.lock().await.recv().await;
    match event {
        Some(ServerEvent::Request {
            texts,
            body,
            pending,
        }) => {
            let request = new_handle()?;
            REQUESTS.with_borrow_mut(|requests| requests.keep(request, pending));
            Ok(("request".to_owned(), request, texts, body.into(), 0))
        }
        Some(ServerEvent::Open(handle, socket)) => {
            socket::keep(handle, socket);
            Ok(("open".to_owned(), handle, Vec::new(), Vec::new(), 0))
        }
        Some(ServerEvent::Socket(event)) => Ok(event.for_script()),
        None => {
            SERVERS.with_borrow_mut(|servers| servers.remove(server));
            Ok(("end".to_owned(), server, Vec::new(), Vec::new(), 0))
        }
    }
}

/// Ends the server and all of its connections. Another one can listen at its port when this returns. Whether it was open.
pub fn close(server: usize) -> bool {
    let stop = SERVERS.with_borrow_mut(|servers| servers.get_mut(server)?.stop.take());
    let Some(Stop {
        _sender: sender,
        port_in_use,
    }) = stop
    else {
        return false;
    };
    drop(sender);
    // Nothing ever comes. It ends when the other end is gone, which the thread of the network does not wait with.
    let _ = port_in_use.recv();
    true
}

/// Answers a request. `headers` has names, each with its value behind it. Whether somebody was still waiting for it.
pub fn respond(
    request: usize,
    status: u16,
    headers: Vec<&[u8]>,
    body: &[u8],
) -> Result<bool, Error> {
    let action = "answering a request";
    // The others are no answer yet.
    let status = Some(status).filter(|status| *status >= 200);
    let status = status.and_then(|status| StatusCode::from_u16(status).ok());
    let mut response = Response::new(Full::new(Bytes::copy_from_slice(body)));
    *response.status_mut() = status.ok_or(Error::UnknownStatus)?;
    for (name, value) in pairs(&headers) {
        let name = HeaderName::from_bytes(name).map_err(failed(action))?;
        // These follow from the body.
        if name != CONTENT_LENGTH && name != TRANSFER_ENCODING {
            let value = HeaderValue::from_bytes(value).map_err(failed(action))?;
            response.headers_mut().append(name, value);
        }
    }
    Ok(answer(request, Answer::Response(response)))
}

/// Makes a WebSocket of a request, if that has asked for one. Then `open` is an event with its handle.
pub fn upgrade(request: usize) -> bool {
    let can_upgrade = REQUESTS.with_borrow(|requests| {
        let request = requests.get(request);
        request.is_some_and(|request| request.can_upgrade)
    });
    can_upgrade && answer(request, Answer::Upgrade)
}

fn answer(request: usize, answer: Answer) -> bool {
    let pending = REQUESTS.with_borrow_mut(|requests| requests.remove(request));
    pending.is_some_and(|pending| pending.answer.send(answer).is_ok())
}

/// What every connection of a server needs.
#[derive(Clone)]
struct Connections {
    events: mpsc::Sender<ServerEvent>,
    has_sockets: bool,
    stopped: watch::Receiver<()>,
}

async fn accept(
    listener: tokio::net::TcpListener,
    is_listening: std::sync::mpsc::Sender<Infallible>,
    encryption: Option<Arc<rustls::ServerConfig>>,
    connections: Connections,
) {
    // When this ends, so do they.
    let mut open = JoinSet::new();
    let mut stopped = connections.stopped.clone();
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            _ = open.join_next(), if !open.is_empty() => continue,
            _ = stopped.changed() => break,
        };
        let Ok((stream, _)) = accepted else {
            // Such as with too many open files. There can be fewer soon.
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            continue;
        };
        // Without it, answers can wait for others. They are slower then, and still right.
        let _ = stream.set_nodelay(true);
        let connections = connections.clone();
        let encryption = encryption.clone();
        open.spawn(async move {
            match encryption {
                Some(encryption) => {
                    if let Ok(stream) = TlsAcceptor::from(encryption).accept(stream).await {
                        connections.serve(stream).await;
                    }
                }
                None => connections.serve(stream).await,
            }
        });
    }
    // In this order.
    drop(listener);
    drop(is_listening);
}

impl Connections {
    /// If this fails, the other side is gone, and nobody is left to be told.
    async fn serve(self, stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
        let answer = service_fn(async |request| Ok::<_, Infallible>(self.answer(request).await));
        let _ = http1::Builder::new()
            .timer(TokioTimer::new())
            .serve_connection(TokioIo::new(stream), answer)
            .with_upgrades()
            .await;
    }

    async fn answer(&self, mut request: Request<Incoming>) -> Response<Full<Bytes>> {
        let can_upgrade = self.has_sockets && asks_for_socket(&request);
        let upgrade = can_upgrade.then(|| hyper::upgrade::on(&mut request));
        let (head, body) = request.into_parts();
        let Ok(body) = Limited::new(body, MAX_TEXT_SIZE).collect().await else {
            return with_status(StatusCode::PAYLOAD_TOO_LARGE);
        };
        let query = head.uri.query().map(|query| format!("?{query}"));
        let mut texts = vec![
            head.method.as_str().into(),
            head.uri.path().into(),
            query.unwrap_or_default().into(),
        ];
        for (name, value) in &head.headers {
            texts.extend([name.as_str().into(), value.as_bytes().to_vec()]);
        }
        let (sender, receiver) = oneshot::channel();
        let event = ServerEvent::Request {
            texts,
            body: body.to_bytes(),
            pending: Pending {
                answer: sender,
                can_upgrade,
            },
        };
        // The script has ended if nobody receives this or answers it.
        if self.events.send(event).await.is_err() {
            return with_status(StatusCode::SERVICE_UNAVAILABLE);
        }
        match (receiver.await, upgrade) {
            (Ok(Answer::Response(response)), _) => response,
            (Ok(Answer::Upgrade), Some(upgrade)) => self.open_socket(&head.headers, upgrade),
            _ => with_status(StatusCode::SERVICE_UNAVAILABLE),
        }
    }

    fn open_socket(&self, headers: &HeaderMap, upgrade: OnUpgrade) -> Response<Full<Bytes>> {
        let Self {
            events, stopped, ..
        } = self.clone();
        tokio::spawn(run_socket(upgrade, events, stopped));
        let mut response = with_status(StatusCode::SWITCHING_PROTOCOLS);
        let answers = response.headers_mut();
        answers.insert(CONNECTION, HeaderValue::from_static("Upgrade"));
        answers.insert(UPGRADE, HeaderValue::from_static("websocket"));
        let key = headers.get(SEC_WEBSOCKET_KEY).map(HeaderValue::as_bytes);
        let accept = derive_accept_key(key.unwrap_or_default()).parse();
        // It is base64.
        answers.extend(accept.ok().map(|accept| (SEC_WEBSOCKET_ACCEPT, accept)));
        let protocols = headers.get(SEC_WEBSOCKET_PROTOCOL);
        let protocols = protocols.and_then(|protocols| protocols.to_str().ok());
        let first = protocols.and_then(|protocols| protocols.split(',').next());
        let first = first.and_then(|first| first.trim().parse().ok());
        answers.extend(first.map(|first| (SEC_WEBSOCKET_PROTOCOL, first)));
        response
    }
}

async fn run_socket(
    upgrade: OnUpgrade,
    events: mpsc::Sender<ServerEvent>,
    mut stopped: watch::Receiver<()>,
) {
    let (Ok(stream), Ok(handle)) = (upgrade.await, new_handle()) else {
        return;
    };
    let stream = WebSocketStream::from_raw_socket(
        TokioIo::new(stream),
        Role::Server,
        Some(socket::config()),
    )
    .await;
    let (socket, from_script) = socket::new();
    let open = ServerEvent::Open(handle, socket);
    if events.send(open).await.is_ok() {
        // 1005 says that there was no code.
        socket::run(stream, handle, from_script, events, 1005, stopped.changed()).await;
    }
}

fn asks_for_socket(request: &Request<Incoming>) -> bool {
    let upgrade = request.headers().get(UPGRADE);
    request.method() == Method::GET
        && upgrade.is_some_and(|name| name.as_bytes().eq_ignore_ascii_case(b"websocket"))
        && request.headers().contains_key(SEC_WEBSOCKET_KEY)
}

fn with_status(status: StatusCode) -> Response<Full<Bytes>> {
    let mut response = Response::default();
    *response.status_mut() = status;
    response
}
