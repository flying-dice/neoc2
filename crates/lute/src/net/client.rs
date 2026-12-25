//! Asks others.

use std::{cell::RefCell, rc::Rc, sync::OnceLock};

use hyper::http::{
    HeaderName, HeaderValue, Method, Request, Uri, header::CONTENT_TYPE, request::Builder,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::{Mutex, mpsc},
};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::{client_async_with_config, tungstenite::client::IntoClientRequest};
use ureq::{
    Agent,
    config::AutoHeaderValue,
    tls::{RootCerts, TlsConfig},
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

type Events = Rc<Mutex<mpsc::Receiver<SocketEvent>>>;

thread_local! {
    /// What comes from the sockets that a script has opened.
    static EVENTS: RefCell<Handles<Events>> = const { RefCell::new(Handles::new()) };
}

/// The status, the headers with each value behind its name, and the body.
pub type Response = (u16, Vec<Vec<u8>>, Vec<u8>);

/// Sends a request and waits for the whole answer. `headers` has names, each with its value behind it.
///
/// As in Lute, a URL without a scheme is one with `http`, and a body without a type counts as one of a form. It follows up to
/// 30 redirections. The names in the answer are in lower case, and a header that is there more than once has its values
/// behind each other, with a comma in between.
pub async fn request(
    url: &str,
    method: &str,
    headers: Vec<&[u8]>,
    body: &[u8],
) -> Result<Response, Error> {
    let action = "network request failed";
    let method = Method::from_bytes(method.as_bytes()).map_err(failed(action))?;
    let request = Request::builder().method(method).uri(uri(url, "http")?);
    let mut request = with_headers(request, &headers)
        .body(body.to_vec())
        .map_err(failed(action))?;
    if !body.is_empty() {
        let of_form = HeaderValue::from_static("application/x-www-form-urlencoded");
        let headers = request.headers_mut();
        headers.entry(CONTENT_TYPE).or_insert(of_form);
    }
    let answer = runtime()?.spawn_blocking(move || {
        let answer = agent().run(request)?;
        let (head, body) = answer.into_parts();
        let body = body
            .into_with_config()
            .limit(MAX_TEXT_SIZE as u64)
            .read_to_vec()?;
        Ok::<_, ureq::Error>((head, body))
    });
    let (head, body) = answer
        .await
        .map_err(failed(action))?
        .map_err(failed(action))?;
    let headers = head.headers.keys().flat_map(|name| {
        let values: Vec<_> = head
            .headers
            .get_all(name)
            .iter()
            .map(HeaderValue::as_bytes)
            .collect();
        [name.as_str().into(), values.join(&b", "[..])]
    });
    Ok((head.status.as_u16(), headers.collect(), body))
}

/// It keeps connections for the next request.
fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();

    AGENT.get_or_init(|| {
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(tls::provider())
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .max_redirects(30)
            .user_agent(AutoHeaderValue::None);
        config.build().into()
    })
}

fn uri(url: &str, scheme: &str) -> Result<Uri, Error> {
    let url = if url.contains("://") {
        url.to_owned()
    } else {
        format!("{scheme}://{url}")
    };
    url.parse().map_err(failed("reading the URL"))
}

fn with_headers(request: Builder, headers: &[&[u8]]) -> Builder {
    pairs(headers).fold(request, |request, (name, value)| {
        request.header(name, value)
    })
}

/// Opens a WebSocket at a URL with `ws` or `wss`, and gives its handle for [`next_event`] and the functions of [`socket`].
pub async fn connect(url: &str, headers: Vec<&[u8]>) -> Result<usize, Error> {
    let action = "websocket connect failed";
    let handle = new_handle()?;
    let uri = uri(url, "ws")?;
    let mut request = uri.clone().into_client_request().map_err(failed(action))?;
    for (name, value) in pairs(&headers) {
        let name = HeaderName::from_bytes(name).map_err(failed(action))?;
        let value = HeaderValue::from_bytes(value).map_err(failed(action))?;
        request.headers_mut().insert(name, value);
    }
    let events = runtime()?.spawn(async move {
        let is_encrypted = uri.scheme_str() == Some("wss");
        let host = uri.host().unwrap_or_default().to_owned();
        let port = uri
            .port_u16()
            .unwrap_or(if is_encrypted { 443 } else { 80 });
        // An address of IPv6 has brackets in a URL.
        let address = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let stream = TcpStream::connect((&*address, port)).await;
        let stream = stream.map_err(failed(action))?;
        stream.set_nodelay(true).map_err(failed(action))?;
        if !is_encrypted {
            return open(request, stream, handle).await;
        }
        let name = address
            .try_into()
            .map_err(failed::<rustls::pki_types::InvalidDnsNameError>(action))?;
        let connector = TlsConnector::from(std::sync::Arc::new(tls::for_client()?));
        let stream = connector.connect(name, stream).await;
        open(request, stream.map_err(failed(action))?, handle).await
    });
    let (socket, events) = events.await.map_err(failed(action))??;
    socket::keep(handle, socket);
    let events = Rc::new(Mutex::new(events));
    EVENTS.with_borrow_mut(|all| all.keep(handle, events));
    Ok(handle)
}

async fn open<S>(
    request: Request<()>,
    stream: S,
    handle: usize,
) -> Result<(Socket, mpsc::Receiver<SocketEvent>), Error>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let opened = client_async_with_config(request, stream, Some(socket::config())).await;
    let (stream, _) = opened.map_err(failed("websocket connect failed"))?;
    let (events, receiver) = mpsc::channel(super::server::WAITING_EVENTS);
    let (socket, from_script) = socket::new();
    // As in Lute, a server that closes without a code has the usual one.
    let run = socket::run(
        stream,
        handle,
        from_script,
        events,
        1000,
        std::future::pending::<()>(),
    );
    tokio::spawn(run);
    Ok((socket, receiver))
}

/// Waits for what happens to a socket next. It ends with `close`, which has a code, and the reason as
/// its body. In between there can be a `text` or `bytes` with a body, `drain`, and an `error`, which says why as its body.
pub async fn next_event(socket: usize) -> Result<Event, Error> {
    let events = EVENTS.with_borrow(|all| all.get(socket).cloned());
    let events = events.ok_or(Error::Disconnected)?;
    let event = events
        .lock()
        .await
        .recv()
        .await
        .ok_or(Error::Disconnected)?;
    if let SocketEvent::Close(..) = event {
        EVENTS.with_borrow_mut(|all| all.remove(socket));
    }
    Ok(event.for_script())
}
