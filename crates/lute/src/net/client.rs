//! Asks others, with libcurl as Lute does.

use std::{
    fmt::Write,
    io, mem,
    path::Path,
    str::Utf8Error,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use curl::easy::{Easy2, Handler, InfoType, List, SslOpt, WriteError};
use tokio::{sync::oneshot, task::AbortHandle};

use super::{add, address::Address, copy, pairs, proxy, room_for_request, runtime, until_zero};
use crate::{MAX_TEXT_SIZE, error::Error};

/// What to ask for.
pub(crate) struct Request {
    pub url: Vec<u8>,
    pub method: Vec<u8>,
    pub body: Vec<u8>,
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
}

#[derive(Default)]
pub(crate) struct Response {
    pub body: Vec<u8>,
    pub status: u32,
    /// As sent, with each name in front of its value.
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
}

/// The body and the status, and the headers with each name in front of its value.
pub type Answer = ((Vec<u8>, u32), Vec<Vec<u8>>);

/// Asks for `url`, and for where that leads to.
///
/// # Errors
///
/// This fails without an answer. It also does for a file: [`fs::request_file`](crate::fs::request_file) reads these, because who may use
/// the network may not always read files.
pub async fn request(
    url: &[u8],
    method: &[u8],
    body: &[u8],
    headers: Vec<&[u8]>,
) -> Result<Answer, Error> {
    refuse_file(url)?;
    request_any(url, method, body, &headers).await
}

/// Whether this is the address of a file, as in `file:///etc/hosts`.
pub fn is_file(url: &[u8]) -> bool {
    Address::new(url).has_scheme("file")
}

/// The opposite, for who may read files but not always use the network.
pub(crate) fn check_file(url: &[u8]) -> Result<(), Error> {
    if !is_file(url) {
        return Err(Error::Network("this is no address of a file".into()));
    }
    Ok(())
}

pub(super) fn refuse_file(url: &[u8]) -> Result<(), Error> {
    if is_file(url) {
        return Err(Error::Network(
            "this needs the permission to read files".into(),
        ));
    }
    Ok(())
}

pub(crate) async fn request_any(
    url: &[u8],
    method: &[u8],
    body: &[u8],
    headers: &[&[u8]],
) -> Result<Answer, Error> {
    let request = Request {
        url: start_of(url).to_vec(),
        method: start_of(until_zero(method)).to_vec(),
        body: copy(body).map_err(|_| Error::NotEnoughMemory)?,
        headers: owned(headers),
    };
    let answer = in_background(move |is_unwanted| perform(request, is_unwanted)).await?;
    let response = answer.map_err(|problem| Error::Network(problem.detailed()))?;
    let headers = response.headers.into_iter();
    let headers = headers.flat_map(|(name, value)| [name, value]);
    Ok(((response.body, response.status), headers.collect()))
}

/// Only what can matter, as many headers can have the same long text.
pub(super) fn owned(headers: &[&[u8]]) -> Vec<(Vec<u8>, Vec<u8>)> {
    /// libcurl leaves out what is longer, with the space in front of a value.
    const LONGEST: usize = 300 << 10;
    /// libcurl sends no request that is much shorter already.
    const ENOUGH: usize = 4 << 20;

    let mut size = 0;
    let headers = pairs(headers);
    headers
        .filter(|(name, value)| name.len() <= LONGEST && value.len() < LONGEST)
        .take_while(|(name, value)| {
            let is_needed = size <= ENOUGH;
            size += name.len() + value.len();
            is_needed
        })
        .map(|(name, value)| (name.to_vec(), value.to_vec()))
        .collect()
}

/// libcurl refuses a longer address or method, so more of one does not matter.
pub(super) fn start_of(text: &[u8]) -> &[u8] {
    const LONGEST: usize = 8_000_000;

    &text[..text.len().min(LONGEST + 1)]
}

/// Whether nobody waits any more for what libcurl does.
pub(super) type IsUnwanted = Arc<AtomicBool>;

/// Lets libcurl work on a thread of its own, as soon as there is [room](room_for_request). If this future is dropped, the action hears of that
/// and has to end, and one that has not begun never does.
pub(super) async fn in_background<R: Send + 'static>(
    action: impl FnOnce(IsUnwanted) -> R + Send + 'static,
) -> Result<R, Error> {
    struct Waiting(IsUnwanted, Option<AbortHandle>);

    impl Drop for Waiting {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
            if let Some(handle) = &self.1 {
                handle.abort();
            }
        }
    }

    let is_unwanted = IsUnwanted::default();
    let is_unwanted_too = is_unwanted.clone();
    let (tell, result) = oneshot::channel();
    let start = move |room: Option<tokio::sync::SemaphorePermit<'static>>| {
        let thread = thread::Builder::new().name("request".into());
        let started = thread.spawn(move || {
            let _room = room;
            let _ = tell.send(action(is_unwanted_too));
        });
        started.map(drop)
    };
    let mut _waiting = None;
    let started = match super::ROOM.try_acquire() {
        Ok(room) => {
            _waiting = Some(Waiting(is_unwanted, None));
            start(Some(room))
        }
        Err(_) => {
            let starting = runtime()?.spawn(async move { start(room_for_request().await) });
            _waiting = Some(Waiting(is_unwanted, Some(starting.abort_handle())));
            starting.await.map_err(io::Error::other).flatten()
        }
    };
    started.map_err(|error| Error::Network(error.to_string()))?;
    result
        .await
        .map_err(|error| Error::Network(error.to_string()))
}

/// As in Lute, where a text ends before its first zero byte.
pub(super) fn header_line(name: &[u8], value: &[u8]) -> Vec<u8> {
    [until_zero(name), b": ", until_zero(value)].concat()
}

/// What libcurl says, or that there is no memory for the answer.
pub(super) enum Problem {
    Curl(curl::Error),
    TooLong,
    /// libcurl's crate takes only UTF-8.
    NotUtf8(&'static str),
}

impl From<curl::Error> for Problem {
    fn from(error: curl::Error) -> Self {
        Self::Curl(error)
    }
}

impl From<Utf8Error> for Problem {
    fn from(_: Utf8Error) -> Self {
        Self::NotUtf8("the method and the headers have to be UTF-8")
    }
}

impl Problem {
    /// The general text for this kind of problem.
    pub fn short(&self) -> &str {
        match self {
            Self::Curl(error) => error.description(),
            Self::TooLong => "Out of memory",
            Self::NotUtf8(text) => text,
        }
    }

    fn detailed(&self) -> String {
        let text = match self {
            Self::Curl(error) => error.extra_description(),
            _ => None,
        };
        as_in_lute(text.unwrap_or(self.short()).trim_end())
    }
}

/// Lute's older libcurl has other words for some problems, and so has its BoringSSL in place of OpenSSL.
fn as_in_lute(text: &str) -> String {
    const UNEXPECTED_END: &str = "unexpected eof while reading";
    const FIRST_ALERT: u32 = 1000;

    let text = text
        .replace("self-signed", "self signed")
        .replace("Could not open file ", "Couldn't open file ")
        .replace("Refused WebSocket upgrade", "Refused WebSockets upgrade");
    if let Some(problem) = text.strip_prefix("SSL certificate OpenSSL verify result: ") {
        let (problem, _code) = problem.rsplit_once(" (").unwrap_or((problem, ""));
        return format!("SSL certificate problem: {problem}");
    }
    let Some(start) = text.rfind("error:") else {
        return text;
    };
    let (before, problem) = text.split_at(start);
    let mut parts = problem.splitn(5, ':').skip(1);
    let (Some(code), Some(reason)) = (parts.next(), parts.nth(2)) else {
        return text;
    };
    let Ok(code) = u32::from_str_radix(code, 16) else {
        return text;
    };
    if reason.contains(UNEXPECTED_END) {
        return format!(
            "{before}error:00000000:invalid library (0):OPENSSL_internal:invalid library (0)"
        );
    }
    // OpenSSL's number has the library in front and the reason in the last 23 bits, but BoringSSL has the reason in the last 12.
    let number = code & 0x7f_ffff;
    let number = match reason {
        "wrong version number" => 0xf7,
        _ if number >= FIRST_ALERT => number,
        _ => return text,
    };
    let reason = reason.to_ascii_uppercase().replace(' ', "_");
    format!(
        "{before}error:{:08x}:SSL routines:OPENSSL_internal:{reason}",
        0x1000_0000 | number
    )
}

/// Waits until all has come.
fn perform(mut request: Request, is_unwanted: IsUnwanted) -> Result<Response, Problem> {
    let mut easy = Easy2::new(Incoming {
        heads: Heads::default(),
        body: Vec::new(),
        is_too_long: false,
        is_unwanted,
    });
    prepare(&mut easy, &mut request)?;
    easy.follow_location(true)?;
    // Only so that `Incoming` sees what is asked.
    easy.verbose(true)?;
    let result = easy.perform();
    let status = easy.response_code()?;
    let incoming = easy.get_mut();
    if incoming.is_too_long {
        return Err(Problem::TooLong);
    }
    result?;
    // Files have some that libcurl made up.
    let headers = if is_file(&request.url) {
        Vec::new()
    } else {
        mem::take(&mut incoming.heads).of_first_answer()
    };
    Ok(Response {
        body: mem::take(&mut incoming.body),
        status,
        headers,
    })
}

pub(super) fn prepare<H>(easy: &mut Easy2<H>, request: &mut Request) -> Result<(), Problem> {
    easy.url(&url_text(&request.url))?;
    easy.progress(true)?;
    trust_system(easy)?;
    proxy::follow_changes(easy, &request.url)?;
    if request.method != b"GET" {
        easy.custom_request(str::from_utf8(&request.method)?)?;
    }
    if !request.body.is_empty() {
        easy.post_fields_copy(&request.body)?;
        // libcurl has its own now.
        request.body = Vec::new();
    }
    if !request.headers.is_empty() {
        let mut list = List::new();
        for (name, value) in &request.headers {
            list.append(str::from_utf8(&header_line(name, value))?)?;
        }
        easy.http_headers(list)?;
    }
    Ok(())
}

/// Takes the certificates that Lute's libcurl looks for, so not those of the variable `SSL_CERT_FILE`. On systems that have them elsewhere,
/// Lute can connect to nobody. There this leaves the place to libcurl's crate.
pub(super) fn trust_system<H>(easy: &mut Easy2<H>) -> Result<(), curl::Error> {
    const FILE: &str = if cfg!(target_vendor = "apple") {
        "/etc/ssl/cert.pem"
    } else {
        "/etc/ssl/certs/ca-certificates.crt"
    };
    const FOLDER: &str = "/etc/ssl/certs";

    easy.ssl_options(SslOpt::new().native_ca(true))?;
    if cfg!(unix) && Path::new(FILE).exists() {
        easy.cainfo(FILE)?;
        if Path::new(FOLDER).exists() {
            easy.capath(FOLDER)?;
        }
    }
    Ok(())
}

struct Incoming {
    heads: Heads,
    body: Vec<u8>,
    is_too_long: bool,
    is_unwanted: IsUnwanted,
}

impl Handler for Incoming {
    fn write(&mut self, bytes: &[u8]) -> Result<usize, WriteError> {
        let is_too_long = self.body.len() + bytes.len() > MAX_TEXT_SIZE;
        self.is_too_long = is_too_long || add(&mut self.body, bytes).is_err();
        Ok(if self.is_too_long { 0 } else { bytes.len() })
    }

    fn header(&mut self, line: &[u8]) -> bool {
        self.heads.add(line);
        true
    }

    fn debug(&mut self, kind: InfoType, data: &[u8]) {
        if matches!(kind, InfoType::HeaderOut) {
            self.heads.ask(data);
        }
    }

    fn progress(&mut self, _: f64, _: f64, _: f64, _: f64) -> bool {
        !self.is_unwanted.load(Ordering::Relaxed)
    }
}

/// What is no UTF-8 is escaped, as libcurl's crate does not take it.
pub(super) fn url_text(url: &[u8]) -> String {
    let url = Address::new(url).escaped();
    let mut text = String::with_capacity(url.len());
    for chunk in url.utf8_chunks() {
        text.push_str(chunk.valid());
        for byte in chunk.invalid() {
            let _ = write!(text, "%{byte:02x}");
        }
    }
    text
}

/// The heads of all answers, also of those that lead to another one.
#[derive(Default)]
pub(super) struct Heads {
    all: Vec<Head>,
    is_inside: bool,
    /// The next one is of a proxy that was asked for a connection.
    asks_proxy: bool,
}

#[derive(Default)]
struct Head {
    /// It leads to another answer to the same request, or it is not of whom the request is for.
    is_before_answer: bool,
    headers: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Heads {
    /// Takes what is sent, in front of its answer. A proxy gets a name with a port, but a script can use the same method for a path.
    pub fn ask(&mut self, request: &[u8]) {
        let target = request.strip_prefix(b"CONNECT ").unwrap_or(b"/");
        let target = target.split(|&byte| byte == b' ').next();
        self.asks_proxy |= target.is_some_and(|target| !target.contains(&b'/'));
    }

    pub fn add(&mut self, line: &[u8]) {
        let text = line.trim_ascii_end();
        if !self.is_inside {
            // Behind a body in chunks there can be more headers, which do not count.
            if line.starts_with(b"HTTP/") {
                let status = text.split(|&byte| byte == b' ').nth(1);
                let says_to_wait = status.is_some_and(|status| status.starts_with(b"1"));
                self.is_inside = true;
                self.all.push(Head {
                    is_before_answer: mem::take(&mut self.asks_proxy) || says_to_wait,
                    headers: Vec::new(),
                });
            }
            return;
        }
        let Some(Head { headers, .. }) = self.all.last_mut() else {
            return;
        };
        if text.is_empty() {
            self.is_inside = false;
        } else if line.starts_with(b" ") || line.starts_with(b"\t") {
            if let Some((_, value)) = headers.last_mut() {
                value.push(b' ');
                value.extend(text.trim_ascii_start());
            }
        } else if let Some(colon) = text.iter().position(|&byte| byte == b':') {
            let (name, value) = text.split_at(colon);
            headers.push((name.to_vec(), value[1..].trim_ascii().to_vec()));
        }
    }

    /// Lute has these, even if that answer leads to another address.
    pub fn of_first_answer(self) -> Vec<(Vec<u8>, Vec<u8>)> {
        let first = self.all.into_iter().find(|head| !head.is_before_answer);
        joined(first.unwrap_or_default().headers)
    }
}

/// The values of the same name as one, with commas.
fn joined(headers: Vec<(Vec<u8>, Vec<u8>)>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut joined: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for (name, value) in headers {
        match joined.iter_mut().find(|(other, _)| *other == name) {
            Some((_, values)) => {
                values.extend(b", ");
                values.extend(value);
            }
            None => joined.push((name, value)),
        }
    }
    joined
}
