//! The server that everyone reaches. It gives each request to the app that its path names.

use std::{
    convert::Infallible, error::Error, future::poll_fn, pin::Pin, sync::Arc, time::Duration,
};

use axum::{
    Router,
    body::{self, Bytes, HttpBody},
    extract::{Request, State},
    http::{
        HeaderMap, HeaderName, HeaderValue, StatusCode,
        header::{CONNECTION, CONTENT_LENGTH, LOCATION, TRAILER, TRANSFER_ENCODING, UPGRADE},
    },
    response::{IntoResponse, Response},
};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use socket2::SockRef;
use tokio::{
    net::TcpListener,
    sync::Semaphore,
    time::{sleep, timeout},
};
use tokio_io_timeout::TimeoutStream;

use crate::{
    app::Name,
    apps::{self, Apps},
    assets,
    body::Body,
    running::RunningApp,
    serving::{Answer, Head, NoAnswer},
};

const APPS: &str = "/apps/";
/// In bytes, as Lute has it for a whole head. Reading a query can copy a value once for each time that its name comes, before the limit of a VM counts it.
pub const LONGEST_URL: usize = 4 << 10;
pub const LARGEST_BODY: usize = 8 << 20;
const NO_ROOM: &str = "the app has no room for the body now";
/// Until the whole head has come, also of the next request on a connection.
const LONGEST_HEAD: Duration = Duration::from_secs(10);
/// For an app that starts with the server.
const LONGEST_WAIT: Duration = Duration::from_secs(10);
const LONGEST_BODY: Duration = Duration::from_secs(30);
/// For a client that takes nothing of an answer. As in Lute.
const LONGEST_WRITE: Duration = Duration::from_secs(10);
/// In bytes. The system asks for more of an answer only once a good part of its buffer is empty. One that grows by itself would take a slow client longer than
/// [`LONGEST_WRITE`].
const SEND_BUFFER: usize = 128 << 10;
/// No answer of an app has this header. With it, a service worker of the app could answer for paths outside of the app. All apps and the console have the same
/// origin, so it could take the token that somebody gives the console. Without it, a browser keeps the worker below the folder of its script.
const WORKER_SCOPE: &str = "service-worker-allowed";
/// No answer of an app has this header either. A page of an app that has the same policy as the console stays connected to the console that it opens in a
/// window, and could read the token there. Without it, the policy of the console separates the two.
const OPENER_POLICY: &str = "cross-origin-opener-policy";
/// A browser sends this header when it fetches the script of a service worker, and pages cannot set it. No app gets a worker, because one could answer for the
/// pages of its app with the headers that [`response_of`] drops. This does not remove a worker that a browser already has.
const WORKER_SCRIPT: &str = "service-worker";

/// The URL of an app, without the server.
pub fn path_of(app: &Name) -> String {
    format!("{APPS}{app}/")
}

/// Answers whatever has no route with the app that its path names.
pub fn router(apps: Arc<Apps>) -> Router {
    Router::new().fallback(answer).with_state(apps)
}

pub async fn serve(listener: TcpListener, router: Router) -> Result<Infallible, Box<dyn Error>> {
    let mut server = http1::Builder::new();
    server
        .timer(TokioTimer::new())
        .header_read_timeout(LONGEST_HEAD);
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // One has gone already, or there are too many open files.
            sleep(Duration::from_millis(10)).await;
            continue;
        };
        let service = TowerToHyperService::new(router.clone());
        // Without it, only slow clients are worse off.
        let _ = SockRef::from(&stream).set_send_buffer_size(SEND_BUFFER);
        let mut stream = TimeoutStream::new(stream);
        stream.set_write_timeout(Some(LONGEST_WRITE));
        let connection = server.serve_connection(TokioIo::new(Box::pin(stream)), service);
        // It fails when the client goes away, or sends no HTTP.
        tokio::spawn(connection);
    }
}

pub type Refusal = (StatusCode, String);

async fn answer(State(apps): State<Arc<Apps>>, request: Request) -> Response {
    match answer_from_app(&apps, request).await {
        Ok(response) => response,
        Err(refusal) => refusal.into_response(),
    }
}

async fn answer_from_app(apps: &Apps, request: Request) -> Result<Response, Refusal> {
    let not_found = |problem| (StatusCode::NOT_FOUND, problem);
    let (parts, body) = request.into_parts();
    // As it was sent, with the `?`.
    let target = parts.uri.path_and_query();
    if target.map_or(0, |target| target.as_str().len()) > LONGEST_URL {
        let problem = format!("the URL has more than {} KiB", LONGEST_URL >> 10);
        return Err((StatusCode::URI_TOO_LONG, problem));
    }
    let Some(path) = parts.uri.path().strip_prefix(APPS) else {
        return Err(not_found(format!("apps are at `{APPS}NAME/`")));
    };
    // Before anything of the app answers, also its files.
    refuse_worker(&parts.headers)?;
    // The path goes to the app as it was sent, so nothing decodes it here.
    let (name, path) = path.split_at(path.find('/').unwrap_or(path.len()));
    let no_app = || not_found(format!("there is no app `{}`", name.escape_debug()));
    let name = Name::new(name).map_err(|_| no_app())?;
    let app = timeout(LONGEST_WAIT, apps.once_started(&name)).await;
    let app = app.map_err(|_| {
        let problem = "the app has not started yet".to_owned();
        (StatusCode::SERVICE_UNAVAILABLE, problem)
    })?;
    let app = app.ok_or_else(no_app)?;
    let query = parts.uri.query();
    let query = query.map_or_else(String::new, |query| format!("?{query}"));
    if path.is_empty() {
        // Otherwise the relative links of its page would lead out of the app.
        let location = format!("{APPS}{name}/{query}");
        return Ok((StatusCode::PERMANENT_REDIRECT, [(LOCATION, location)]).into_response());
    }

    let apps::State::Running(app) = app else {
        let problem = "the app does not run".to_owned();
        return Err((StatusCode::BAD_GATEWAY, problem));
    };
    if let Some(file) = assets::answer(&app.app, &parts.method, path) {
        return Ok(file);
    }

    let headers = parts.headers.iter();
    let headers = headers.map(|(name, value)| (name.to_string(), value.as_bytes().to_vec()));
    let head = Head {
        // As in Lute.
        method: parts.method.as_str().to_ascii_uppercase(),
        path: path.to_owned(),
        query,
        headers: headers.collect(),
    };
    let room = app.rooms.bodies.clone();
    let body = read_body(body, LONGEST_BODY, room, NO_ROOM).await?;
    ask(&app, head, body).await
}

/// Whatever the value is, since only `script` has a meaning and no app needs another.
fn refuse_worker(headers: &HeaderMap) -> Result<(), Refusal> {
    if headers.contains_key(WORKER_SCRIPT) {
        let problem = "apps cannot have service workers".to_owned();
        return Err((StatusCode::FORBIDDEN, problem));
    }
    Ok(())
}

pub fn no_room() -> Refusal {
    (StatusCode::SERVICE_UNAVAILABLE, NO_ROOM.to_owned())
}

/// What the scripts of the app answer, as a client gets it.
pub async fn ask(app: &RunningApp, head: Head, body: Body) -> Result<Response, Refusal> {
    let answer = app.answer(head, body).await.map_err(|problem| {
        let (status, problem) = match problem {
            NoAnswer::Stopped => (
                StatusCode::BAD_GATEWAY,
                "the app stopped before it answered",
            ),
            NoAnswer::TooLate => (
                StatusCode::GATEWAY_TIMEOUT,
                "the app did not answer in time",
            ),
            NoAnswer::Busy => (
                StatusCode::SERVICE_UNAVAILABLE,
                "too many requests wait for the app",
            ),
            NoAnswer::LargeHead => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "the head of the app's answer is too large",
            ),
            NoAnswer::NoRoom => (
                StatusCode::SERVICE_UNAVAILABLE,
                "the app has no room for the answer now",
            ),
        };
        (status, problem.to_owned())
    })?;
    response_of(answer).ok_or_else(|| {
        let problem = "the app gave an answer that is not HTTP".to_owned();
        (StatusCode::INTERNAL_SERVER_ERROR, problem)
    })
}

/// `no_room` is what to say if the body finds no room in `room`.
pub async fn read_body(
    body: body::Body,
    longest: Duration,
    room: Arc<Semaphore>,
    no_room: &str,
) -> Result<Body, Refusal> {
    let body = timeout(longest, read_all(body, Body::new(room), no_room)).await;
    body.unwrap_or_else(|_| {
        let problem = "the body did not come in time".to_owned();
        Err((StatusCode::REQUEST_TIMEOUT, problem))
    })
}

async fn read_all(mut body: body::Body, mut read: Body, no_room: &str) -> Result<Body, Refusal> {
    let too_large = || {
        let problem = format!("the body has more than {} MiB", LARGEST_BODY >> 20);
        (StatusCode::PAYLOAD_TOO_LARGE, problem)
    };
    if body.size_hint().lower() > LARGEST_BODY as u64 {
        // Before it comes, if the head says it.
        return Err(too_large());
    }
    while let Some(frame) = poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await {
        let frame = frame.map_err(|_| {
            let problem = "the body did not come to its end".to_owned();
            (StatusCode::BAD_REQUEST, problem)
        })?;
        // Otherwise it has headers behind the body, which Lute has no place for.
        let Ok(bytes) = frame.into_data() else {
            continue;
        };
        if read.content.len() + bytes.len() > LARGEST_BODY {
            return Err(too_large());
        }
        // Waiting could last forever, if all of the others wait for the rest of theirs too.
        read.add(&bytes)
            .ok_or_else(|| (StatusCode::SERVICE_UNAVAILABLE, no_room.to_owned()))?;
    }
    // It has grown in steps, and may wait for long.
    read.content.shrink_to_fit();
    Ok(read)
}

/// `None` if there is no way to send it.
fn response_of(answer: Answer) -> Option<Response> {
    /// The server writes these itself.
    const OF_THE_CONNECTION: [HeaderName; 5] = [
        CONNECTION,
        CONTENT_LENGTH,
        TRAILER,
        TRANSFER_ENCODING,
        UPGRADE,
    ];

    let number = answer.status.split(|&byte| byte == b' ').next()?;
    let status = StatusCode::from_bytes(number).ok()?;
    // For one that only informs, the client would wait for another answer.
    if status.is_informational() {
        return None;
    }
    let mut response = Response::new(Bytes::from_owner(answer.body).into());
    *response.status_mut() = status;
    for (name, value) in answer.headers {
        let name = HeaderName::from_bytes(&name).ok()?;
        let value = HeaderValue::from_bytes(&value).ok()?;
        let is_managed = [WORKER_SCOPE, OPENER_POLICY].contains(&name.as_str());
        if !OF_THE_CONNECTION.contains(&name) && !is_managed {
            response.headers_mut().append(name, value);
        }
    }
    Some(response)
}

#[cfg(test)]
mod tests {
    use hyper::service::Service;

    use super::*;
    use crate::kv_store::KvStore;

    fn answer_with(headers: &[(&str, &str)]) -> Answer {
        let headers = headers.iter();
        let headers =
            headers.map(|(name, value)| (name.as_bytes().into(), value.as_bytes().into()));
        Answer {
            status: b"200 OK".to_vec(),
            headers: headers.collect(),
            body: Body::new(Arc::new(Semaphore::new(0))),
        }
    }

    #[test]
    fn a_worker_of_an_app_stays_below_its_script() {
        for name in [
            "Service-Worker-Allowed",
            "service-worker-allowed",
            "SERVICE-WORKER-ALLOWED",
        ] {
            // Twice, since each header of an answer is added for itself.
            let answer = answer_with(&[
                (name, "/"),
                ("Content-Type", "text/javascript"),
                (name, "/console/"),
            ]);
            let response = response_of(answer).unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{name}");
            assert!(!response.headers().contains_key(WORKER_SCOPE), "{name}");
            assert_eq!(response.headers()["content-type"], "text/javascript");
        }
    }

    #[tokio::test]
    async fn no_app_is_asked_for_the_script_of_a_worker() {
        let apps = Arc::new(Apps::new(1, 0, None, KvStore::in_memory()));
        let service = TowerToHyperService::new(router(apps));
        // There is no such app, so 403 instead of 404 shows that the refusal comes before the app is looked for.
        for (path, header, expected) in [
            ("/apps/shop/worker.js", None, 404),
            (
                "/apps/shop/worker.js",
                Some(("Service-Worker", "script")),
                403,
            ),
            ("/apps/shop/", Some(("service-worker", "")), 403),
            ("/apps/shop", Some(("Service-Worker", "other")), 403),
            ("/apps/shop/", Some(("X-Service-Worker", "script")), 404),
        ] {
            let mut request = Request::get(path);
            if let Some((name, value)) = header {
                request = request.header(name, value);
            }
            let request = request.body(body::Body::empty()).unwrap();
            let status = service.call(request).await.unwrap().status();
            assert_eq!(status.as_u16(), expected, "{path} {header:?}");
        }
    }

    #[test]
    fn an_app_has_no_say_in_what_its_windows_share_with_the_console() {
        for name in [
            "Cross-Origin-Opener-Policy",
            "cross-origin-opener-policy",
            "CROSS-ORIGIN-OPENER-POLICY",
        ] {
            let answer = answer_with(&[
                (name, "same-origin"),
                ("Content-Type", "text/html"),
                (name, "same-origin-allow-popups"),
            ]);
            let response = response_of(answer).unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{name}");
            assert!(!response.headers().contains_key(OPENER_POLICY), "{name}");
            assert_eq!(response.headers()["content-type"], "text/html");
        }
    }

    #[test]
    fn all_other_headers_of_an_app_stay() {
        let sent = [
            ("cache-control", "no-cache"),
            ("cross-origin-resource-policy", "same-origin"),
            ("service-worker", "script"),
            ("set-cookie", "a=1"),
            ("set-cookie", "b=2"),
            ("x-service-worker-allowed", "/"),
        ];
        let response = response_of(answer_with(&sent)).unwrap();
        let headers = response.headers().iter();
        let headers = headers.map(|(name, value)| (name.as_str(), value.to_str().unwrap()));
        let mut headers: Vec<_> = headers.collect();
        // Stable, so that the two cookies keep their order.
        headers.sort_by_key(|(name, _)| *name);
        assert_eq!(headers, sent);
    }
}
