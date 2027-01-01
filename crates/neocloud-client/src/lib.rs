//! Sends single requests to the API of a NeoCloud server, and waits for each answer.
//!
//! Errors are fixed texts, without addresses, credentials or anything that the server sent. No request is repeated and no
//! redirect is followed. After an error of a change, the server may have made it nevertheless, so look before you repeat it.

use std::{env, io::Read, time::Duration};

use rustls::crypto::aws_lc_rs;
use serde_json::Value;
use ureq::{
    Agent, Body, http,
    tls::{RootCerts, TlsConfig},
};
use url::{Host, Url};

const SERVER_VARIABLE: &str = "NEOCLOUD_URL";
const TOKEN_VARIABLE: &str = "NEOCLOUD_API_TOKEN";
/// For a whole request. Changes wait for each other on the server, and each can take minutes.
const LONGEST_REQUEST: Duration = Duration::from_secs(600);
const LONGEST_CONNECT: Duration = Duration::from_secs(30);
/// In bytes.
const LARGEST_ANSWER: u64 = 8 << 20;
/// A plain setting with fewer bytes, such as `on`, is also part of ordinary words.
const SHORT_SETTING: usize = 8;
/// So often can JSON be in a text of JSON. An answer with more is refused.
const MOST_ESCAPES: usize = 8;

/// All that the server calls a capability. An answer with another one is searched for settings there too.
const CAPABILITIES: [&str; 11] = [
    "@neocloud/env",
    "@neocloud/http",
    "@neocloud/json",
    "@neocloud/kv",
    "@neocloud/log",
    "@neocloud/sql",
    "@neocloud/unicode",
    "@neocloud/url",
    "@neocloud/uuid",
    "kv://apps/registry",
    "legacy",
];
const STATES: [&str; 3] = ["starting", "running", "failed"];
const SETTING_KINDS: [&str; 2] = ["plain", "secret"];

const NO_SERVER: &str = "name a server, or set NEOCLOUD_URL";
const NO_TOKEN: &str = "NEOCLOUD_API_TOKEN is not set";
const BAD_SERVER: &str = "the server must be such as `https://cloud.example.com`, without a path, a query or credentials";
const NOT_PRIVATE: &str = "the server must have HTTPS, unless it is on this computer";
const BAD_TOKEN: &str = "the token must have only visible ASCII characters";
const BAD_PATH: &str = "the path of the request is not valid";
const TOO_SLOW: &str = "the server took too long, and may still make the change";
const NO_ANSWER: &str = "no answer of the server arrived. It may have made the change";
const BROKEN_ANSWER: &str =
    "the answer of the server did not arrive completely or in time. It may have made the change";
const TOO_LARGE: &str = "the answer of the server is too large. It may have made the change";
const NO_JSON: &str = "the answer of the server is no JSON. It may have made the change";
const ECHO: &str = "the answer of the server has a credential or a submitted value in it, so it is withheld. It may have made the change";

/// Has no `Debug`, so that nobody prints the token.
///
/// Each request takes a path with `/api/`, such as `/api/apps`, and returns the status and the JSON of the answer. For
/// 204 and for all statuses but 2xx, redirects too, the body is not read and the value is `Null`.
///
/// An answer is an error if the token is in it, or a value from `settings` or `secrets` of the request, also if JSON
/// escapes it. A plain setting of fewer than 8 bytes counts only as a whole word. In the answer to an access change, a
/// plain setting does not count in what the server says anyway: the fields that it always has, the name of this app, and
/// known states, capabilities and kinds of settings.
pub struct Client {
    agent: Agent,
    /// Without a `/` at its end.
    origin: String,
    token: String,
}

impl Client {
    /// Takes the token from `NEOCLOUD_API_TOKEN`, and the server from `NEOCLOUD_URL` unless one is given.
    pub fn from_env(server: Option<&str>) -> Result<Self, String> {
        Self::from_variables(server, |name| env::var(name).ok())
    }

    fn from_variables(
        server: Option<&str>,
        variable: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let server = server.map(str::to_owned);
        let server = server
            .or_else(|| variable(SERVER_VARIABLE))
            .ok_or(NO_SERVER)?;
        let token = variable(TOKEN_VARIABLE).ok_or(NO_TOKEN)?;
        Self::new(&server, &token)
    }

    /// `server` is an origin with HTTPS, or with HTTP if it is `localhost` or a loopback address.
    pub fn new(server: &str, token: &str) -> Result<Self, String> {
        Self::with_timeout(server, token, LONGEST_REQUEST)
    }

    fn with_timeout(server: &str, token: &str, within: Duration) -> Result<Self, String> {
        let origin = origin_of(server)?;
        if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(BAD_TOKEN.to_owned());
        }
        // Fails if one is chosen already, which serves as well.
        let _ = aws_lc_rs::default_provider().install_default();
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .https_only(origin.starts_with("https://"))
            // Otherwise it takes one from the environment, which would see the token of a server with HTTP.
            .proxy(None)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            // A connection that the server has closed meanwhile would fail a change.
            .max_idle_connections(0)
            .user_agent("neocloud-client")
            .timeout_connect(Some(LONGEST_CONNECT))
            .timeout_global(Some(within));
        Ok(Self {
            agent: config.build().into(),
            origin,
            token: token.to_owned(),
        })
    }

    /// Reads what is at the path, which can have a query.
    pub fn get(&self, path: &str) -> Result<(u16, Value), String> {
        let request = self.agent.get(self.address(path)?);
        let sent = request.header("authorization", self.authorization()).call();
        self.answer(sent, path, &Value::Null)
    }

    /// Removes what is at the path.
    pub fn delete(&self, path: &str) -> Result<(u16, Value), String> {
        let request = self.agent.delete(self.address(path)?);
        let sent = request.header("authorization", self.authorization()).call();
        self.answer(sent, path, &Value::Null)
    }

    /// Posts JSON, such as an access change.
    pub fn post(&self, path: &str, json: &Value) -> Result<(u16, Value), String> {
        let body = json.to_string();
        let sent = self.send(path, "application/json", body.as_bytes())?;
        self.answer(sent, path, json)
    }

    /// Posts a `.tar.gz`.
    pub fn upload(&self, path: &str, archive: &[u8]) -> Result<(u16, Value), String> {
        let sent = self.send(path, "application/gzip", archive)?;
        self.answer(sent, path, &Value::Null)
    }

    fn send(&self, path: &str, kind: &str, body: &[u8]) -> Result<Sent, String> {
        let request = self.agent.post(self.address(path)?);
        let request = request.header("authorization", self.authorization());
        Ok(request.header("content-type", kind).send(body))
    }

    fn authorization(&self) -> String {
        format!("Bearer {}", self.token)
    }

    fn address(&self, path: &str) -> Result<String, String> {
        let address = format!("{}{path}", self.origin);
        // What the parser would change, such as `..`, a `\` or a space, could lead elsewhere.
        let is_exact = Url::parse(&address).is_ok_and(|url| url.as_str() == address);
        if !path.starts_with("/api/") || path.contains('#') || !is_exact {
            return Err(BAD_PATH.to_owned());
        }
        Ok(address)
    }

    fn answer(&self, sent: Sent, path: &str, submitted: &Value) -> Result<(u16, Value), String> {
        // The text of an error can have the address in it.
        let response = sent.map_err(|error| match error {
            ureq::Error::Timeout(_) => TOO_SLOW,
            _ => NO_ANSWER,
        })?;
        let status = response.status().as_u16();
        if status == 204 || !response.status().is_success() {
            return Ok((status, Value::Null));
        }
        let mut content = Vec::new();
        // One more byte shows that it is too large.
        let body = response.into_body().into_reader();
        body.take(LARGEST_ANSWER + 1)
            .read_to_end(&mut content)
            .map_err(|_| BROKEN_ANSWER)?;
        if content.len() as u64 > LARGEST_ANSWER {
            return Err(TOO_LARGE.to_owned());
        }
        let value: Value = serde_json::from_slice(&content).map_err(|_| NO_JSON)?;
        let settings = settings_of(submitted);
        let has_setting = || match app_of_access(path) {
            Some(app) => access_has_any(&value, app, submitted, &settings),
            None => has_any(&value, &settings),
        };
        if has_any(&value, &self.credentials(submitted)) || has_setting() {
            return Err(ECHO.to_owned());
        }
        Ok((status, value))
    }

    /// What no answer to this request may have anywhere.
    fn credentials<'a>(&'a self, submitted: &'a Value) -> Vec<Hidden<'a>> {
        let texts = [self.token.as_str()]
            .into_iter()
            .chain(texts_of(submitted, "secrets"));
        let credentials = texts.map(|text| Hidden {
            text,
            only_as_word: false,
        });
        credentials.collect()
    }
}

fn settings_of(submitted: &Value) -> Vec<Hidden<'_>> {
    let settings = texts_of(submitted, "settings").map(|text| Hidden {
        text,
        only_as_word: text.len() < SHORT_SETTING,
    });
    settings.collect()
}

/// Without empty ones, as each text has an empty one in it.
fn texts_of<'a>(submitted: &'a Value, field: &str) -> impl Iterator<Item = &'a str> + use<'a> {
    let values = submitted.get(field).and_then(Value::as_object);
    let values = values.into_iter().flat_map(|values| values.values());
    values
        .filter_map(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// The app whose access is at this path.
fn app_of_access(path: &str) -> Option<&str> {
    let app = path.strip_prefix("/api/apps/")?.strip_suffix("/access")?;
    (!app.contains(['/', '?'])).then_some(app)
}

type Sent = Result<http::Response<Body>, ureq::Error>;

/// Returns it without a `/` at its end.
fn origin_of(server: &str) -> Result<String, String> {
    // Before the parser, which drops some of this silently.
    let (_, rest) = server.split_once("://").ok_or(BAD_SERVER)?;
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    let is_blank = |part: char| part.is_whitespace() || part.is_control();
    if server.contains(is_blank) || authority.contains(['/', '\\', '?', '#', '@']) {
        return Err(BAD_SERVER.to_owned());
    }
    let url = Url::parse(server).map_err(|_| BAD_SERVER)?;
    let is_loopback = match url.host().ok_or(BAD_SERVER)? {
        Host::Domain(name) => name == "localhost",
        Host::Ipv4(address) => address.is_loopback(),
        Host::Ipv6(address) => address.is_loopback(),
    };
    match url.scheme() {
        "https" => {}
        "http" if is_loopback => {}
        _ => return Err(NOT_PRIVATE.to_owned()),
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

struct Hidden<'a> {
    text: &'a str,
    only_as_word: bool,
}

impl Hidden<'_> {
    fn is_in(&self, text: &str) -> bool {
        if !self.only_as_word {
            return text.contains(self.text);
        }
        let is_part = |next: char| next.is_alphanumeric() || next == '_' || next == '-';
        text.match_indices(self.text).any(|(start, found)| {
            !text[..start].ends_with(is_part) && !text[start + found.len()..].starts_with(is_part)
        })
    }
}

fn has_any(value: &Value, hidden: &[Hidden<'_>]) -> bool {
    match value {
        Value::Null | Value::Bool(_) => false,
        // A short setting such as `3` is no echo in the number of a version.
        Value::Number(number) => {
            let number = number.to_string();
            let mut hidden = hidden.iter().filter(|hidden| !hidden.only_as_word);
            hidden.any(|hidden| hidden.is_in(&number))
        }
        Value::String(text) => text_has_any(text, hidden),
        Value::Array(values) => values.iter().any(|value| has_any(value, hidden)),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| text_has_any(key, hidden) || has_any(value, hidden)),
    }
}

/// Whether the answer to an access change has any of the settings, other than in what the server says anyway. Each part
/// that is not exactly as expected is searched like any other answer.
fn access_has_any(answer: &Value, app: &str, submitted: &Value, settings: &[Hidden<'_>]) -> bool {
    let Some(fields) = answer.as_object() else {
        return has_any(answer, settings);
    };
    let is_one_of =
        |value: &Value, known: &[&str]| value.as_str().is_some_and(|text| known.contains(&text));
    let is_submitted = |name: &str| {
        let mut kinds = ["settings", "secrets"].into_iter();
        kinds.any(|kind| submitted[kind].get(name).is_some())
    };
    fields.iter().any(|(field, value)| match field.as_str() {
        "name" => value.as_str() != Some(app) && has_any(value, settings),
        "state" => !is_one_of(value, &STATES) && has_any(value, settings),
        "version" | "pending" | "problem" => has_any(value, settings),
        "requested" | "granted" | "unmet" | "unused" => match value.as_array() {
            Some(names) => names
                .iter()
                .any(|name| !is_one_of(name, &CAPABILITIES) && has_any(name, settings)),
            None => has_any(value, settings),
        },
        "settings" => match value.as_object() {
            Some(kinds) => kinds.iter().any(|(name, kind)| {
                (!is_submitted(name) && text_has_any(name, settings))
                    || (!is_one_of(kind, &SETTING_KINDS) && has_any(kind, settings))
            }),
            None => has_any(value, settings),
        },
        _ => text_has_any(field, settings) || has_any(value, settings),
    })
}

/// Looks also at what the text is once its JSON escapes are undone, as it can quote JSON.
fn text_has_any(text: &str, hidden: &[Hidden<'_>]) -> bool {
    let is_shown = |text: &str| hidden.iter().any(|hidden| hidden.is_in(text));
    if is_shown(text) {
        return true;
    }
    let mut unescaped = unescape(text);
    for _ in 0..MOST_ESCAPES {
        let Some(text) = unescaped else {
            return false;
        };
        if is_shown(&text) {
            return true;
        }
        unescaped = unescape(&text);
    }
    unescaped.is_some()
}

/// Undoes one level of JSON escapes, and leaves each other `\` as it is. `None` if there are no escapes.
fn unescape(text: &str) -> Option<String> {
    let mut unescaped = String::with_capacity(text.len());
    let mut rest = text;
    let mut has_escapes = false;
    while let Some(start) = rest.find('\\') {
        unescaped.push_str(&rest[..start]);
        rest = &rest[start..];
        let (character, length) = match escape(rest) {
            Some(escape) => {
                has_escapes = true;
                escape
            }
            None => ('\\', 1),
        };
        unescaped.push(character);
        rest = &rest[length..];
    }
    unescaped.push_str(rest);
    has_escapes.then_some(unescaped)
}

/// The character of the escape that the text starts with, and the length of the escape.
fn escape(text: &str) -> Option<(char, usize)> {
    let character = match text.as_bytes().get(1)? {
        b'"' => '"',
        b'\\' => '\\',
        b'/' => '/',
        b'b' => '\u{8}',
        b'f' => '\u{c}',
        b'n' => '\n',
        b'r' => '\r',
        b't' => '\t',
        b'u' => {
            let first = utf16_unit(text)?;
            if let Some(character) = char::from_u32(first.into()) {
                return Some((character, 6));
            }
            let second = utf16_unit(&text[6..])?;
            let character = char::decode_utf16([first, second]).next()?.ok()?;
            return Some((character, 12));
        }
        _ => return None,
    };
    Some((character, 2))
}

/// Of a text that starts such as `\u00e9`.
fn utf16_unit(text: &str) -> Option<u16> {
    let digits = text.strip_prefix("\\u")?.get(..4)?;
    // The parser would take a `+` too.
    let is_hexadecimal = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    is_hexadecimal.then(|| u16::from_str_radix(digits, 16).ok())?
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    use serde_json::json;

    use super::*;

    const TOKEN: &str = "token-0123456789";

    type Outcome = Result<(u16, Value), String>;

    /// Answers one request, and fails if there is another. Returns the request as well.
    fn exchange(answer: &str, call: impl FnOnce(&Client) -> Outcome) -> (String, Outcome) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let client = Client::new(&server, TOKEN).unwrap();
        let (request, outcome) = thread::scope(|scope| {
            let request = scope.spawn(|| serve_one(&listener, answer));
            let outcome = call(&client);
            (request.join().unwrap(), outcome)
        });
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err(), "there was a second request");
        if let Err(problem) = &outcome {
            assert!(!problem.contains(TOKEN) && !problem.contains("127.0.0.1"));
        }
        (request, outcome)
    }

    fn serve_one(listener: &TcpListener, answer: &str) -> String {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut request = String::new();
        while !request.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut request).unwrap(), 0);
        }
        let head = request.to_ascii_lowercase();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "));
        let mut body = vec![0; length.map_or(0, |length| length.parse().unwrap())];
        reader.read_exact(&mut body).unwrap();
        // The client may have gone, as for an answer that is too large.
        let _ = (&stream).write_all(answer.as_bytes());
        request + &String::from_utf8(body).unwrap()
    }

    fn with_body(status: &str, body: &str) -> String {
        let length = body.len();
        format!("HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}")
    }

    fn get(answer: &str) -> Outcome {
        exchange(answer, |client| client.get("/api/apps")).1
    }

    /// What comes of an access change to which the server answers with this.
    fn change(change: &Value, answer: &Value) -> Outcome {
        let answer = with_body("200 OK", &answer.to_string());
        exchange(&answer, |client| {
            client.post("/api/apps/shop/access", change)
        })
        .1
    }

    fn problem(server: &str, token: &str) -> String {
        Client::new(server, token).err().expect(server)
    }

    #[test]
    fn requests_have_the_token_and_their_body() {
        let answer = with_body("200 OK", r#"{"ok":true}"#);
        let expected = Ok((200, json!({ "ok": true })));

        let (request, outcome) = exchange(&answer, |client| client.get("/api/apps/a/logs?limit=2"));
        assert_eq!(outcome, expected);
        assert!(request.starts_with("GET /api/apps/a/logs?limit=2 HTTP/1.1\r\n"));
        assert!(request.contains(&format!("authorization: Bearer {TOKEN}\r\n")));

        let body = json!({ "version": 3 });
        let (request, outcome) =
            exchange(&answer, |client| client.post("/api/apps/a/rollback", &body));
        assert_eq!(outcome, expected);
        assert!(request.starts_with("POST /api/apps/a/rollback "));
        assert!(request.contains("content-type: application/json\r\n"));
        assert!(request.ends_with("\r\n\r\n{\"version\":3}"));

        let (request, outcome) = exchange(&answer, |client| {
            client.upload("/api/apps/a/deployments", b"archive")
        });
        assert_eq!(outcome, expected);
        assert!(request.contains("content-type: application/gzip\r\n"));
        assert!(request.ends_with("\r\n\r\narchive"));
    }

    #[test]
    fn no_content_is_null() {
        let answer = "HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n";
        let (request, outcome) = exchange(answer, |client| client.delete("/api/apps/a"));
        assert_eq!(outcome, Ok((204, Value::Null)));
        assert!(request.starts_with("DELETE /api/apps/a "));
    }

    #[test]
    fn refusals_have_only_their_status() {
        for (status, code) in [
            ("401 Unauthorized", 401),
            ("409 Conflict", 409),
            ("502 Bad Gateway", 502),
        ] {
            assert_eq!(get(&with_body(status, TOKEN)), Ok((code, Value::Null)));
        }
    }

    #[test]
    fn redirects_are_not_followed() {
        for (status, code) in [("302 Found", 302), ("307 Temporary Redirect", 307)] {
            let answer = format!(
                "HTTP/1.1 {status}\r\nlocation: /api/other\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            );
            assert_eq!(get(&answer), Ok((code, Value::Null)));
            let (_, outcome) = exchange(&answer, |client| client.post("/api/apps", &json!({})));
            assert_eq!(outcome, Ok((code, Value::Null)));
        }
    }

    #[test]
    fn broken_answers_are_errors() {
        for body in ["", "<html>", "{\"apps\":", "{} {}"] {
            assert_eq!(get(&with_body("200 OK", body)), Err(NO_JSON.to_owned()));
        }
        let cut_off = "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\n{}";
        assert_eq!(get(cut_off), Err(BROKEN_ANSWER.to_owned()));
        let large = " ".repeat(LARGEST_ANSWER as usize + 1);
        assert_eq!(get(&with_body("200 OK", &large)), Err(TOO_LARGE.to_owned()));
    }

    #[test]
    fn a_change_without_an_answer_is_not_repeated() {
        let (_, outcome) = exchange("", |client| client.post("/api/apps", &json!({})));
        assert_eq!(outcome, Err(NO_ANSWER.to_owned()));
    }

    #[test]
    fn requests_end_in_time() {
        // Connections arrive, and nobody answers.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let client = Client::with_timeout(&server, TOKEN, Duration::from_millis(200)).unwrap();
        assert_eq!(client.get("/api/apps"), Err(TOO_SLOW.to_owned()));
    }

    #[test]
    fn an_echoed_token_is_withheld() {
        let escaped = TOKEN.replace('t', "\\u0074");
        let twice = json!(json!({ "sent": TOKEN }).to_string()).to_string();
        for body in [
            format!(r#"{{"apps":[{{"name":"Bearer {TOKEN}"}}]}}"#),
            format!(r#"{{"{TOKEN}":1}}"#),
            format!(r#"["{escaped}"]"#),
            // Escaped once more, in a text that quotes JSON.
            json!([escaped]).to_string(),
            json!([json!(escaped).to_string()]).to_string(),
            twice,
        ] {
            assert_eq!(
                get(&with_body("200 OK", &body)),
                Err(ECHO.to_owned()),
                "{body}"
            );
        }
    }

    #[test]
    fn echoed_values_are_withheld() {
        let secret = "a\"b\\c\n\u{1f600}";
        let quoted = json!({ "API_KEY": secret }).to_string();
        for field in ["secrets", "settings"] {
            let sent = json!({ field: { "API_KEY": secret, "OLD": null } });
            for answer in [
                json!({ "problem": format!("got {secret}!") }),
                json!({ secret: 1 }),
                json!([quoted]),
                json!([json!(quoted).to_string()]),
                json!([quoted.replace('\u{1f600}', "\\ud83d\\ude00")]),
            ] {
                assert_eq!(change(&sent, &answer), Err(ECHO.to_owned()), "{answer}");
            }
        }
        let sent = json!({ "secrets": { "PIN": "4711" } });
        for answer in [json!({ "pin": 4711 }), json!(["x4711x"])] {
            assert_eq!(change(&sent, &answer), Err(ECHO.to_owned()), "{answer}");
        }
    }

    #[test]
    fn short_settings_are_found_as_words() {
        let sent = json!({ "settings": { "CACHE": "on", "LEVEL": "3", "EMPTY": "" } });
        let access = json!({
            "name": "shop-3",
            "version": 3,
            "settings": { "CACHE": "plain", "LEVEL": "plain", "EMPTY": "plain" },
        });
        assert_eq!(change(&sent, &access), Ok((200, access)));
        for answer in [json!(["CACHE=on"]), json!({ "on": 1 }), json!(["3"])] {
            assert_eq!(change(&sent, &answer), Err(ECHO.to_owned()), "{answer}");
        }
    }

    fn access() -> Value {
        json!({
            "name": "shop",
            "version": 3,
            "state": "running",
            "problem": null,
            "pending": false,
            "requested": ["@neocloud/http", "kv://apps/registry"],
            "granted": ["@neocloud/http"],
            "unmet": ["kv://apps/registry"],
            "unused": ["legacy"],
            "settings": { "MODE": "plain", "API_KEY": "secret" },
        })
    }

    #[test]
    fn settings_can_be_what_an_access_answer_says_anyway() {
        for value in [
            "shop",
            "running",
            "plain",
            "secret",
            "http",
            "@neocloud/http",
            "registry",
            "legacy",
            "name",
            "requested",
            "MODE",
        ] {
            let sent = json!({ "settings": { "MODE": value } });
            assert_eq!(change(&sent, &access()), Ok((200, access())), "{value}");
            // A secret or the token is withheld wherever it is.
            let sent = json!({ "secrets": { "MODE": value } });
            assert_eq!(change(&sent, &access()), Err(ECHO.to_owned()), "{value}");
        }
        let mut answer = access();
        answer["name"] = TOKEN.into();
        assert_eq!(change(&json!({}), &answer), Err(ECHO.to_owned()));
    }

    #[test]
    fn settings_are_withheld_in_the_rest_of_an_access_answer() {
        for value in ["pears", "pears-and-plums"] {
            let sent = json!({ "settings": { "MODE": value } });
            for (field, echo) in [
                ("name", json!(value)),
                ("state", json!(value)),
                ("version", json!(value)),
                ("pending", json!(value)),
                ("problem", json!(format!("MODE is {value}"))),
                ("requested", json!(["@neocloud/http", value])),
                ("granted", json!([format!("@neocloud/{value}")])),
                ("unmet", json!(value)),
                ("unused", json!([[value]])),
                ("settings", json!({ "MODE": value })),
                ("settings", json!({ value: "plain" })),
                ("settings", json!([value])),
                ("other", json!(value)),
                (value, json!(1)),
            ] {
                let mut answer = access();
                answer[field] = echo;
                assert_eq!(change(&sent, &answer), Err(ECHO.to_owned()), "{answer}");
            }
        }
        // What is fine in one place is none in another.
        for (value, field) in [("running", "name"), ("shop", "state"), ("plain", "problem")] {
            let mut answer = access();
            answer[field] = value.into();
            let sent = json!({ "settings": { "MODE": value } });
            assert_eq!(change(&sent, &answer), Err(ECHO.to_owned()), "{answer}");
        }
    }

    #[test]
    fn only_access_answers_can_say_settings() {
        let sent = json!({ "settings": { "MODE": "shop" } });
        let answer = with_body("200 OK", &access().to_string());
        for path in [
            "/api/apps/shop/rollback",
            "/api/apps/other/access",
            "/api/apps/a/shop/access",
        ] {
            let (_, outcome) = exchange(&answer, |client| client.post(path, &sent));
            assert_eq!(outcome, Err(ECHO.to_owned()), "{path}");
        }
    }

    #[test]
    fn escapes_that_do_not_end_are_refused() {
        assert!(!text_has_any(r"C:\new \x \u12 \ud800 \", &[]));
        assert!(text_has_any(&"\\".repeat(1 << 10), &[]));
    }

    #[test]
    fn servers_are_origins_with_https_or_on_this_computer() {
        for server in [
            "https://cloud.example.com",
            "https://cloud.example.com:8443/",
            "http://localhost:8080",
            "http://127.0.0.1:8080/",
            "http://[::1]:8080",
        ] {
            let client = Client::new(server, TOKEN).expect(server);
            let expected = format!("{}/api/apps", server.trim_end_matches('/'));
            assert_eq!(client.address("/api/apps"), Ok(expected));
        }
        for server in [
            "http://cloud.example.com",
            "http://localhost.example.com",
            "http://10.0.0.1",
            "http://0.0.0.0",
            "ftp://localhost",
        ] {
            assert_eq!(problem(server, TOKEN), NOT_PRIVATE, "{server}");
        }
        for server in [
            "",
            "cloud.example.com",
            "https://",
            "https:///cloud.example.com",
            "https://user:secret@cloud.example.com",
            "https://@cloud.example.com",
            "https://cloud.example.com/api",
            "https://cloud.example.com/.",
            "https://cloud.example.com//",
            "https://cloud.example.com\\a",
            "https://cloud.example.com?",
            "https://cloud.example.com/#",
            " https://cloud.example.com",
            "https://cloud.example.com\n",
            "https://cloud.example.com:port",
        ] {
            assert_eq!(problem(server, TOKEN), BAD_SERVER, "{server}");
        }
    }

    #[test]
    fn tokens_fit_into_a_header() {
        for token in ["", "a b", "a\r\nb", "é"] {
            assert_eq!(problem("https://cloud.example.com", token), BAD_TOKEN);
        }
    }

    #[test]
    fn paths_stay_in_the_api() {
        let client = Client::new("https://cloud.example.com", TOKEN).unwrap();
        for path in [
            "",
            "/",
            "api/apps",
            "/apps/shop/",
            "//example.com/api/",
            "@example.com/api/",
            "/api/../apps/shop/",
            "/api/%2e%2e/apps/shop/",
            "/api/a\\b",
            "/api/a b",
            "/api/a\r\nb",
            "/api/é",
            "/api/apps#a",
        ] {
            assert_eq!(client.get(path), Err(BAD_PATH.to_owned()), "{path}");
        }
    }

    #[test]
    fn a_given_server_comes_before_the_environment() {
        let variable = |name: &str| match name {
            SERVER_VARIABLE => Some("https://environment.example.com".to_owned()),
            TOKEN_VARIABLE => Some(TOKEN.to_owned()),
            _ => None,
        };
        let origin = |server| Client::from_variables(server, variable).unwrap().origin;
        assert_eq!(origin(None), "https://environment.example.com");
        assert_eq!(
            origin(Some("https://given.example.com")),
            "https://given.example.com"
        );

        let missing = |server: Option<&str>, name: &str| {
            let client =
                Client::from_variables(server, |asked| variable(asked).filter(|_| asked != name));
            client.err().unwrap()
        };
        assert_eq!(missing(None, SERVER_VARIABLE), NO_SERVER);
        assert_eq!(
            missing(Some("https://given.example.com"), TOKEN_VARIABLE),
            NO_TOKEN
        );
    }
}
