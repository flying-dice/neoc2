//! A request that an operator sends to one version of an app, to see what it answers.
//!
//! It goes straight to the VMs of that app, as one from outside does, and never over the network. So it cannot reach another app or another server. The app
//! gets what the operator has written down for it, and nothing of the request to the API, which has the token.

use std::{borrow::Cow, future::poll_fn, pin::Pin};

use axum::{
    body::{self, HttpBody},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header, uri::PathAndQuery},
    response::Response,
};
use serde_json::{Map, Value, json};

use crate::{
    app::{Name, Version},
    assets,
    body::Body,
    http::{self, LONGEST_URL, Refusal},
    running::RunningApp,
    serving::Head,
};

/// In bytes, of the JSON that describes it.
pub const LARGEST_REQUEST: usize = 1 << 20;
/// In bytes. What is behind it is left out of the answer to the operator.
pub const LARGEST_ANSWER: usize = 256 << 10;
const MOST_HEADERS: usize = 64;
/// In bytes, with the names.
const LARGEST_HEADERS: usize = 16 << 10;
const METHODS: [Method; 7] = [
    Method::GET,
    Method::HEAD,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
    Method::OPTIONS,
];
/// The host that the app sees. No such one can exist, so nobody takes a link to it for the real one.
const HOST: &str = "test.invalid";

/// Credentials, where the request is from, and what belongs to a connection.
const REFUSED_HEADERS: [&str; 19] = [
    "authorization",
    "connection",
    "content-length",
    "cookie",
    "cookie2",
    "expect",
    "forwarded",
    "host",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "set-cookie",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "via",
    "x-real-ip",
];
const REFUSED_START: &str = "x-forwarded-";

pub struct TestRequest {
    /// The live one without it.
    pub version: Option<Version>,
    method: Method,
    target: PathAndQuery,
    headers: Vec<(String, Vec<u8>)>,
    body: String,
}

/// The number of a version in JSON.
pub fn version_of(number: &Value) -> Option<Version> {
    Version::new(u32::try_from(number.as_u64()?).ok()?)
}

impl TestRequest {
    /// A field that this does not know is an error, so that nobody takes one for granted that does nothing.
    pub fn parse(app: &Name, content: &[u8]) -> Result<Self, String> {
        let content = serde_json::from_slice(content);
        let Ok(Value::Object(fields)) = content else {
            return Err("the body has to be a JSON object".to_owned());
        };
        let mut request = Self {
            version: None,
            method: Method::GET,
            target: PathAndQuery::from_static("/"),
            headers: Vec::new(),
            body: String::new(),
        };
        for (name, value) in fields {
            match name.as_str() {
                "version" => {
                    let version = version_of(&value);
                    request.version =
                        Some(version.ok_or("`version` has to be a whole number from 1")?);
                }
                "method" => request.method = method(&value)?,
                "path" => request.target = target(app, &value)?,
                "headers" => request.headers = headers(&value)?,
                "body" => {
                    let Value::String(body) = value else {
                        return Err("`body` has to be a text".to_owned());
                    };
                    request.body = body;
                }
                _ => {
                    return Err(format!(
                        "a test request has no `{}`, only `version`, `method`, `path`, `headers` and `body`",
                        name.escape_debug()
                    ));
                }
            }
        }
        Ok(request)
    }

    /// What a client at the URL of the app would get, if this version were live, or why there is no answer of the app. Only the status of it if the app knows
    /// values of an operator, which could be anywhere else.
    pub async fn send(self, app: &RunningApp) -> Value {
        let method = self.method.clone();
        let answer = self.answer_from(app).await;
        if app.app.hides_messages() {
            let (outcome, status) = match &answer {
                Ok(response) => ("answered", response.status()),
                Err((status, _)) => ("no_answer", *status),
            };
            return json!({ "outcome": outcome, "status": status.as_u16(), "redacted": true });
        }
        match answer {
            Ok(response) => {
                let (parts, body) = response.into_parts();
                let (start, is_cut) = if can_have_body(&method, parts.status) {
                    start_of(body).await
                } else {
                    (Vec::new(), false)
                };
                let (body, is_binary) = text_of(&start, is_cut);
                json!({
                    "outcome": "answered",
                    "status": parts.status.as_u16(),
                    "headers": view_of(&parts.headers),
                    "body": body,
                    "binary": is_binary,
                    "truncated": is_cut,
                })
            }
            Err((status, problem)) => json!({
                "outcome": "no_answer",
                "status": status.as_u16(),
                "problem": { "message": problem },
            }),
        }
    }

    async fn answer_from(self, app: &RunningApp) -> Result<Response, Refusal> {
        let path = self.target.path();
        if let Some(file) = assets::answer(&app.app, &self.method, path) {
            return Ok(file);
        }
        let mut body = Body::new(app.rooms.bodies.clone());
        body.add(self.body.as_bytes()).ok_or_else(http::no_room)?;
        let mut headers = self.headers;
        headers.push(("host".to_owned(), HOST.into()));
        if !self.body.is_empty() {
            let length = self.body.len().to_string();
            headers.push(("content-length".to_owned(), length.into_bytes()));
        }
        let query = self.target.query();
        let head = Head {
            method: self.method.as_str().to_owned(),
            path: path.to_owned(),
            query: query.map_or_else(String::new, |query| format!("?{query}")),
            headers,
        };
        http::ask(app, head, body).await
    }
}

fn method(value: &Value) -> Result<Method, String> {
    let mut methods = METHODS.into_iter();
    let method = methods.find(|method| value.as_str() == Some(method.as_str()));
    method.ok_or_else(|| {
        let methods = METHODS.map(|method| format!("`{method}`")).join(", ");
        format!("`method` has to be one of {methods}")
    })
}

/// In the app, from its `/` on. A whole URL is refused, and so is what would not be sent as it is, or what is too long once the app's place is in front of it.
fn target(app: &Name, value: &Value) -> Result<PathAndQuery, String> {
    let wrong = || {
        format!(
            "`path` has to start with `/`, as behind the name of the app, with at most {} KiB of visible ASCII characters and no `#`",
            LONGEST_URL >> 10
        )
    };
    let text = value.as_str().ok_or_else(wrong)?;
    let is_plain = text
        .bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b'#');
    if !text.starts_with('/') || !is_plain {
        return Err(wrong());
    }
    // The server counts this too when a client sends the request.
    let place = format!("/apps/{app}");
    if place.len() + text.len() > LONGEST_URL {
        return Err(format!(
            "`path` is too long: with `{place}` in front, it may have at most {} KiB",
            LONGEST_URL >> 10
        ));
    }
    text.parse().map_err(|_| wrong())
}

fn headers(value: &Value) -> Result<Vec<(String, Vec<u8>)>, String> {
    let wrong = || "`headers` has to be an object with texts that can be headers".to_owned();
    let fields = value.as_object().ok_or_else(wrong)?;
    let mut headers = Vec::new();
    let mut size = 0;
    for (name, value) in fields {
        let value = value.as_str().ok_or_else(wrong)?;
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| wrong())?;
        let value = HeaderValue::from_str(value).map_err(|_| wrong())?;
        let name = name.as_str();
        if REFUSED_HEADERS.contains(&name) || name.starts_with(REFUSED_START) {
            return Err(format!("a test request cannot have the header `{name}`"));
        }
        size += name.len() + value.len();
        headers.push((name.to_owned(), value.as_bytes().to_vec()));
    }
    if headers.len() > MOST_HEADERS || size > LARGEST_HEADERS {
        return Err(format!(
            "a test request may have {MOST_HEADERS} headers and {} KiB of them",
            LARGEST_HEADERS >> 10
        ));
    }
    Ok(headers)
}

/// By their names, and several with one name in one text. A cookie can be somebody's login, so its value stays here.
fn view_of(headers: &HeaderMap) -> Value {
    let mut view = Map::new();
    for name in headers.keys() {
        let values = headers.get_all(name).iter();
        let value = if name == header::SET_COOKIE {
            "[redacted]".to_owned()
        } else {
            let values = values.map(|value| String::from_utf8_lossy(value.as_bytes()));
            values.collect::<Vec<_>>().join(", ")
        };
        view.insert(name.to_string(), value.into());
    }
    Value::Object(view)
}

/// Whether HTTP sends the body of such an answer. The server leaves out any other, whatever the app gives.
fn can_have_body(method: &Method, status: StatusCode) -> bool {
    *method != Method::HEAD && !matches!(status, StatusCode::NO_CONTENT | StatusCode::NOT_MODIFIED)
}

/// At most [`LARGEST_ANSWER`] of it, and whether there is more.
async fn start_of(mut body: body::Body) -> (Vec<u8>, bool) {
    let mut start = Vec::new();
    while let Some(Ok(frame)) = poll_fn(|context| Pin::new(&mut body).poll_frame(context)).await {
        let Ok(bytes) = frame.into_data() else {
            continue;
        };
        let room = LARGEST_ANSWER - start.len();
        if bytes.len() > room {
            start.extend_from_slice(&bytes[..room]);
            return (start, true);
        }
        start.extend_from_slice(&bytes);
    }
    (start, false)
}

/// As a text, and whether it is none. Then `U+FFFD` is in place of what is no UTF-8.
fn text_of(content: &[u8], is_cut: bool) -> (String, bool) {
    let content = match str::from_utf8(content) {
        // Within its last character.
        Err(error) if is_cut && error.error_len().is_none() => &content[..error.valid_up_to()],
        _ => content,
    };
    let text = String::from_utf8_lossy(content);
    let is_binary = matches!(text, Cow::Owned(_));
    (text.into_owned(), is_binary)
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, sync::Arc};

    use crate::{
        app::{App, AppFiles, MAIN},
        body::Rooms,
        kv_store::KvStore,
        manifest,
        services::Services,
    };

    use super::*;

    #[tokio::test]
    async fn only_the_status_is_shown_of_an_app_with_values_of_an_operator() {
        let manifest =
            r#"{ "apis": ["neocloud:env", "neocloud:http"], "vars": { "TOKEN": "pears" } }"#;
        // A header with a line break is no HTTP, so there is no answer then.
        let script = "local http = require('@neocloud/http')
            local token = require('@neocloud/env').get('TOKEN')
            http.on_request(function(request)
                local value = if request.path == '/bad' then token .. '\\n' else token
                return http.response(201, token, { ['x-token'] = value })
            end)";
        for hides_messages in [false, true] {
            let files = BTreeMap::from([
                (MAIN.to_owned(), script.as_bytes().to_vec()),
                (manifest::FILE.to_owned(), manifest.into()),
            ]);
            let mut app = App::new(Name::new("shop").unwrap(), AppFiles::from(files)).unwrap();
            app.manifest.as_mut().unwrap().hides_messages = hides_messages;
            let services = Arc::new(Services::new(&app, Arc::new(KvStore::in_memory())));
            let app = RunningApp::start(Arc::new(app), Rooms::default(), 1, 0, None, services);
            let app = app.await.unwrap();
            for (path, outcome, status) in [("/", "answered", 201), ("/bad", "no_answer", 500)] {
                let request = json!({ "path": path }).to_string();
                let request = TestRequest::parse(&app.app.name, request.as_bytes()).unwrap();
                let view = request.send(&app).await;
                if hides_messages {
                    let expected =
                        json!({ "outcome": outcome, "status": status, "redacted": true });
                    assert_eq!(view, expected);
                } else {
                    assert_eq!(
                        (&view["outcome"], &view["status"]),
                        (&json!(outcome), &json!(status))
                    );
                    assert!(view.get("redacted").is_none());
                    assert_eq!(view["body"] == "pears", path == "/");
                }
            }
        }
    }

    fn parse(request: &Value) -> Result<TestRequest, String> {
        TestRequest::parse(&Name::new("shop").unwrap(), request.to_string().as_bytes())
    }

    fn refusal(request: &Value) -> String {
        let parsed = parse(request);
        parsed.err().unwrap_or_else(|| panic!("{request} is taken"))
    }

    #[test]
    fn the_place_of_the_app_counts_for_the_longest_url() {
        for name in ["a", "shop", &"a".repeat(48)] {
            let app = Name::new(name).unwrap();
            let room = LONGEST_URL - format!("/apps/{name}").len();
            for start in ["/", "/find?q="] {
                let longest = format!("{start}{}", "a".repeat(room - start.len()));
                let request = json!({ "path": longest }).to_string();
                let request = TestRequest::parse(&app, request.as_bytes()).unwrap();
                assert_eq!(request.target.as_str(), longest);

                // Less than the limit without the place of the app.
                let longer = format!("{longest}a");
                assert!(longer.len() < LONGEST_URL);
                let request = json!({ "path": longer }).to_string();
                let problem = TestRequest::parse(&app, request.as_bytes()).err().unwrap();
                assert!(problem.contains("`path` is too long"), "{problem}");
            }
        }
    }

    #[test]
    fn a_request_is_for_the_live_version_unless_it_says_more() {
        let request = parse(&json!({})).unwrap();
        assert_eq!((request.version, request.method), (None, Method::GET));
        assert_eq!(request.target.as_str(), "/");
        let request = json!({
            "version": 2,
            "method": "POST",
            "path": "//other.test/a%20b?c=d",
            "headers": { "X-Kind": "fruit" },
            "body": "pears",
        });
        let request = parse(&request).unwrap();
        assert_eq!(request.version, Version::new(2));
        // No host: all of it is a path in the app.
        assert_eq!(request.target.path(), "//other.test/a%20b");
        assert_eq!(request.target.query(), Some("c=d"));
        assert_eq!(request.headers, [("x-kind".to_owned(), b"fruit".to_vec())]);
        assert_eq!(request.body, "pears");
    }

    #[test]
    fn credentials_and_other_places_are_refused() {
        for name in REFUSED_HEADERS.into_iter().chain(["X-Forwarded-For"]) {
            for name in [name.to_owned(), name.to_ascii_uppercase()] {
                let problem = refusal(&json!({ "headers": { name.as_str(): "hunter2" } }));
                assert!(problem.contains("cannot have the header"), "{problem}");
                assert!(!problem.contains("hunter2"), "{problem}");
            }
        }
        for path in [
            "",
            "a",
            "http://other.test/",
            "/a b",
            "/a#b",
            "/\r\nX: y",
            "/ä",
        ] {
            assert!(refusal(&json!({ "path": path })).contains("`path`"));
        }
        let long = "a".repeat(LONGEST_URL);
        assert!(refusal(&json!({ "path": format!("/{long}") })).contains("`path`"));
        for request in [
            json!({ "url": "http://other.test/" }),
            json!({ "version": 0 }),
            json!({ "version": "1" }),
            json!({ "method": "CONNECT" }),
            json!({ "method": "get" }),
            json!({ "headers": { "x": "a\r\nb: c" } }),
            json!({ "headers": { "x": 1 } }),
            json!({ "body": {} }),
            json!([]),
        ] {
            refusal(&request);
        }
        let many: Map<_, _> = (0..=MOST_HEADERS)
            .map(|number| (format!("x-{number}"), json!("")))
            .collect();
        refusal(&json!({ "headers": many }));
        let large = "a".repeat(LARGEST_HEADERS);
        refusal(&json!({ "headers": { "x": large } }));
    }

    #[test]
    fn null_is_no_way_to_leave_a_field_out() {
        for name in ["version", "method", "path", "headers", "body", "url"] {
            let problem = refusal(&json!({ name: null }));
            assert!(problem.contains(&format!("`{name}`")), "{problem}");
        }
    }

    #[test]
    fn only_what_http_sends_has_a_body() {
        for (method, status, expected) in [
            (Method::GET, StatusCode::OK, true),
            (Method::GET, StatusCode::NOT_FOUND, true),
            (Method::HEAD, StatusCode::OK, false),
            (Method::GET, StatusCode::NO_CONTENT, false),
            (Method::POST, StatusCode::NO_CONTENT, false),
            (Method::GET, StatusCode::NOT_MODIFIED, false),
        ] {
            let found = can_have_body(&method, status);
            assert_eq!(found, expected, "{method} {status}");
        }
    }

    #[tokio::test]
    async fn a_large_answer_is_cut_between_characters() {
        // One byte in front, so that the limit is within a character.
        let large = format!("a{}", "ü".repeat(LARGEST_ANSWER));
        let (start, is_cut) = start_of(large.into()).await;
        assert_eq!((start.len(), is_cut), (LARGEST_ANSWER, true));
        let (text, is_binary) = text_of(&start, is_cut);
        assert_eq!((text.len(), is_binary), (LARGEST_ANSWER - 1, false));

        let (start, is_cut) = start_of("a".repeat(LARGEST_ANSWER).into()).await;
        assert_eq!((start.len(), is_cut), (LARGEST_ANSWER, false));
        assert_eq!(text_of(b"a\xff", false), ("a\u{fffd}".to_owned(), true));
    }

    #[test]
    fn cookies_of_an_answer_are_not_shown() {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("set-cookie", "session=hunter2"),
            ("x-kind", "one"),
            ("x-kind", "two"),
        ] {
            headers.append(name, HeaderValue::from_static(value));
        }
        let expected = json!({ "set-cookie": "[redacted]", "x-kind": "one, two" });
        assert_eq!(view_of(&headers), expected);
    }
}
