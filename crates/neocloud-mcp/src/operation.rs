//! What a call of a tool asks the API for, and what comes of it.

use base64::{Engine, engine::general_purpose::STANDARD};
use neocloud_client::Client;
use rmcp::model::JsonObject;
use serde_json::{Value, json};

/// As the server has it.
pub const LONGEST_NAME: usize = 48;
/// As the server has it.
pub const MOST_LOG_ENTRIES: u64 = 100;
/// In bytes, as the server has it.
const LARGEST_ARCHIVE: usize = 8 << 20;
pub const LONGEST_ARCHIVE_TEXT: usize = LARGEST_ARCHIVE.div_ceil(3) * 4;
/// What each gzip file starts with.
const GZIP: [u8; 2] = [0x1f, 0x8b];

const LOOK_FIRST: &str = "The outcome is unknown: the change may have been made. Do not repeat it. Show the user what list_revisions and get_app say now, and let the user decide.";

/// Unlike a deployment, a rollback can also be refused because of the release that the version came from.
const ROLLBACK_CONFLICT: &str = "HTTP 409: the version needs a grant, its secrets cannot be read, or the tag of its release has other content now. Nothing has changed. The operator has to review the access of the app and check the source of its releases first. A grant does not help if the tag was replaced: then the older content needs a new tag, or has to be deployed by hand.";

/// The requests that the tools need.
pub trait Api: Send + Sync + 'static {
    fn get(&self, path: &str) -> Answer;
    fn post(&self, path: &str, json: &Value) -> Answer;
    fn upload(&self, path: &str, archive: &[u8]) -> Answer;
}

/// The status and the JSON, or a fixed text if no valid answer arrived.
pub type Answer = Result<(u16, Value), String>;

impl Api for Client {
    fn get(&self, path: &str) -> Answer {
        self.get(path)
    }

    fn post(&self, path: &str, json: &Value) -> Answer {
        self.post(path, json)
    }

    fn upload(&self, path: &str, archive: &[u8]) -> Answer {
        self.upload(path, archive)
    }
}

/// Has only valid values, so its paths lead nowhere else.
#[derive(Debug, PartialEq)]
pub enum Operation {
    PlatformInfo,
    ListApps,
    GetApp { name: String },
    ListRevisions { name: String },
    GetRevision { name: String, version: u32 },
    ReadLogs { name: String, limit: Option<u64> },
    DeployApp { name: String, archive: Vec<u8> },
    RollbackApp { name: String, version: u32 },
}

#[derive(Debug, PartialEq)]
pub enum NotCalled {
    UnknownTool,
    /// Has the text for the caller, without the value.
    Invalid(String),
}

impl Operation {
    pub fn parse(tool: &str, arguments: JsonObject) -> Result<Self, NotCalled> {
        let mut arguments = Arguments(arguments);
        let operation = match tool {
            "platform_info" => Self::PlatformInfo,
            "list_apps" => Self::ListApps,
            "get_app" => Self::GetApp {
                name: arguments.name()?,
            },
            "list_revisions" => Self::ListRevisions {
                name: arguments.name()?,
            },
            "get_revision" => Self::GetRevision {
                name: arguments.name()?,
                version: arguments.version()?,
            },
            "read_logs" => Self::ReadLogs {
                name: arguments.name()?,
                limit: arguments.limit()?,
            },
            "deploy_app" => Self::DeployApp {
                name: arguments.name()?,
                archive: arguments.archive()?,
            },
            "rollback_app" => Self::RollbackApp {
                name: arguments.name()?,
                version: arguments.version()?,
            },
            _ => return Err(NotCalled::UnknownTool),
        };
        arguments.finish()?;
        Ok(operation)
    }

    /// Blocks until the server has answered, which can take minutes.
    pub fn perform(self, api: &impl Api) -> Result<Value, String> {
        match self {
            Self::PlatformInfo => {
                let health = read(api, "/api/health", |health| health["status"].is_string())?;
                let capabilities = read(api, "/api/capabilities", |capabilities| {
                    capabilities["operations"].is_array()
                })?;
                Ok(json!({ "health": health, "capabilities": capabilities }))
            }
            Self::ListApps => read(api, "/api/apps", |apps| apps["apps"].is_array()),
            Self::GetApp { name } => live_app(api, &name),
            Self::ListRevisions { name } => {
                let path = format!("/api/apps/{name}/deployments");
                read(api, &path, |versions| versions["deployments"].is_array())
            }
            Self::GetRevision { name, version } => {
                let path = format!("/api/apps/{name}/deployments/{version}");
                read(api, &path, |found| {
                    found["version"] == version
                        && found["live"].is_boolean()
                        && found["entry"].is_string()
                        && found["files"].is_array()
                })
            }
            Self::ReadLogs { name, limit } => {
                let query = limit.map_or_else(String::new, |limit| format!("?limit={limit}"));
                let path = format!("/api/apps/{name}/logs{query}");
                read(api, &path, |logs| logs["logs"].is_array())
            }
            Self::DeployApp { name, archive } => {
                let path = format!("/api/apps/{name}/deployments");
                let version = confirmed(api.upload(&path, &archive), 201, &name)?;
                verified(api, &name, version)
            }
            Self::RollbackApp { name, version } => {
                let path = format!("/api/apps/{name}/rollback");
                let answer = api.post(&path, &json!({ "version": version }));
                if let Ok((409, _)) = answer {
                    return Err(ROLLBACK_CONFLICT.to_owned());
                }
                if confirmed(answer, 200, &name)? != version {
                    return Err(format!(
                        "HTTP 200, but the server named another version than {version}. {LOOK_FIRST}"
                    ));
                }
                verified(api, &name, version)
            }
        }
    }
}

/// Each field is taken out, so what remains is not known.
struct Arguments(JsonObject);

impl Arguments {
    fn name(&mut self) -> Result<String, NotCalled> {
        let is_allowed =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
        match self.0.remove("name") {
            Some(Value::String(name))
                if (1..=LONGEST_NAME).contains(&name.len())
                    && name.bytes().all(is_allowed)
                    && !name.starts_with('-')
                    && !name.ends_with('-') =>
            {
                Ok(name)
            }
            _ => Err(invalid(&format!(
                "`name` has to be the name of an app: up to {LONGEST_NAME} of `a` to `z`, `0` to `9` and `-` between them"
            ))),
        }
    }

    fn version(&mut self) -> Result<u32, NotCalled> {
        let version = self.0.remove("version");
        let version = version.and_then(|version| version.as_u64()?.try_into().ok());
        version
            .filter(|version| *version > 0)
            .ok_or_else(|| invalid("`version` has to be a whole number from 1"))
    }

    fn limit(&mut self) -> Result<Option<u64>, NotCalled> {
        let Some(limit) = self.0.remove("limit") else {
            return Ok(None);
        };
        let limit = limit.as_u64();
        let limit = limit.filter(|limit| (1..=MOST_LOG_ENTRIES).contains(limit));
        let problem = || {
            format!("`limit` has to be a whole number from 1 to {MOST_LOG_ENTRIES}, or left out")
        };
        limit.map(Some).ok_or_else(|| invalid(&problem()))
    }

    fn archive(&mut self) -> Result<Vec<u8>, NotCalled> {
        let Some(Value::String(text)) = self.0.remove("archive_base64") else {
            return Err(invalid(
                "`archive_base64` has to be a text with the content of a .tar.gz",
            ));
        };
        let too_large = || {
            let size = LARGEST_ARCHIVE >> 20;
            invalid(&format!("the archive has more than {size} MiB"))
        };
        if text.len() > LONGEST_ARCHIVE_TEXT {
            return Err(too_large());
        }
        let archive = STANDARD.decode(text).map_err(|_| {
            invalid("`archive_base64` has to be standard base64 with padding and without line breaks, not a path or a URL")
        })?;
        if archive.len() > LARGEST_ARCHIVE {
            return Err(too_large());
        }
        // Words such as `main` are base64 as well.
        if !archive.starts_with(&GZIP) {
            return Err(invalid(
                "`archive_base64` has to be the content of a .tar.gz, and this is not gzip",
            ));
        }
        Ok(archive)
    }

    fn finish(self) -> Result<(), NotCalled> {
        if self.0.is_empty() {
            return Ok(());
        }
        Err(invalid(
            "there is a field that this tool does not have. Its input schema lists all fields",
        ))
    }
}

fn invalid(problem: &str) -> NotCalled {
    NotCalled::Invalid(format!("{problem}. Nothing was sent to NeoCloud."))
}

fn live_app(api: &impl Api, name: &str) -> Result<Value, String> {
    let path = format!("/api/apps/{name}");
    read(api, &path, |app| {
        app["name"] == name && app["state"].is_string() && version_of(app).is_some()
    })
}

fn version_of(app: &Value) -> Option<u32> {
    let version = app["version"].as_u64()?.try_into().ok();
    version.filter(|version| *version > 0)
}

fn read(api: &impl Api, path: &str, is_valid: impl Fn(&Value) -> bool) -> Result<Value, String> {
    match api.get(path) {
        Ok((200, answer)) if is_valid(&answer) => Ok(answer),
        Ok((status @ 200..=299, _)) => Err(format!(
            "HTTP {status}, but the answer is not one of the NeoCloud API. Check NEOCLOUD_URL."
        )),
        Ok((status, _)) => Err(refusal(status)),
        // The text of the client is for changes as well.
        Err(_) => Err("No valid answer of NeoCloud arrived: it cannot be reached, took too long or sent something else. Check NEOCLOUD_URL and the server. Reading can be repeated.".to_owned()),
    }
}

/// The version that the server says it has made live.
fn confirmed(answer: Answer, success: u16, name: &str) -> Result<u32, String> {
    let (status, app) =
        answer.map_err(|problem| format!("No confirmation arrived: {problem}. {LOOK_FIRST}"))?;
    match status {
        _ if status == success => version_of(&app)
            .filter(|_| app["name"] == name && app["state"] == "running")
            .ok_or_else(|| {
                format!("HTTP {status}, but the answer does not confirm the change. {LOOK_FIRST}")
            }),
        300..=499 | 503 => Err(refusal(status)),
        _ => Err(format!("HTTP {status}: the change failed. {LOOK_FIRST}")),
    }
}

/// The app as the server shows it after the change, if that version runs.
fn verified(api: &impl Api, name: &str, version: u32) -> Result<Value, String> {
    let confirmed = format!("NeoCloud confirmed version {version}");
    let app = live_app(api, name).map_err(|problem| {
        format!("{confirmed}, but it could not be verified afterwards. Do not repeat the change, call get_app. {problem}")
    })?;
    if version_of(&app) != Some(version) || app["state"] != "running" {
        return Err(format!(
            "{confirmed}, but the app has changed since or does not run. Do not repeat the change. Show the user what get_app says now, and let the user decide."
        ));
    }
    Ok(app)
}

/// Says what the status means in the API. What the server wrote can have texts of the app in it, so it is not shown.
fn refusal(status: u16) -> String {
    let meaning = match status {
        300..=399 => "the server redirects, which is not followed. Correct NEOCLOUD_URL.",
        400 => "the server refused the request as not valid. Correct the arguments.",
        401 => {
            "the token is wrong. The operator has to correct NEOCLOUD_API_TOKEN and start this MCP server again. Do not repeat the request."
        }
        403 => "access is denied. The operator has to check what is in front of the server.",
        404 => {
            "there is no such app or version, or this server does not have the operation. Call list_apps or list_revisions."
        }
        405 => "this server does not have the operation.",
        408 => "the request took too long to arrive, and nothing has changed. Send it again.",
        409 => {
            "the version needs a grant, or its secrets cannot be read. Nothing has changed. The operator has to review the access of the app first."
        }
        413 => "the archive is too large. Make it smaller.",
        422 => {
            "the app does not run, or the archive is not valid. It did not go live, but what its code wrote to the database stays. Call read_logs for the reason."
        }
        500 => "the database of the server fails. Call platform_info for its health.",
        502 | 504 => "what is in front of the server got no answer from it. Try again later.",
        503 => "the server is busy. Look at the current state, and try again later.",
        _ => "the server did not do what was asked.",
    };
    format!("HTTP {status}: {meaning}")
}

#[cfg(test)]
pub mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use super::*;

    /// Gives the answers in their order, and keeps the requests.
    pub struct Fake {
        answers: Mutex<VecDeque<Answer>>,
        requests: Mutex<Vec<String>>,
    }

    impl Fake {
        pub fn new(answers: impl IntoIterator<Item = Answer>) -> Self {
            Self {
                answers: Mutex::new(answers.into_iter().collect()),
                requests: Mutex::default(),
            }
        }

        fn answer(&self, request: String) -> Answer {
            self.requests.lock().unwrap().push(request);
            let answer = self.answers.lock().unwrap().pop_front();
            answer.expect("there is a request too many")
        }
    }

    impl Api for Fake {
        fn get(&self, path: &str) -> Answer {
            self.answer(format!("GET {path}"))
        }

        fn post(&self, path: &str, json: &Value) -> Answer {
            self.answer(format!("POST {path} {json}"))
        }

        fn upload(&self, path: &str, archive: &[u8]) -> Answer {
            self.answer(format!("UPLOAD {path} {}", archive.len()))
        }
    }

    const SECRET: &str = "hunter2-hunter2";

    fn object(value: Value) -> JsonObject {
        match value {
            Value::Object(fields) => fields,
            _ => panic!("{value} is no object"),
        }
    }

    /// What comes of the call, and the requests it made.
    fn call(
        tool: &str,
        arguments: Value,
        answers: impl IntoIterator<Item = Answer>,
    ) -> (Result<Value, String>, Vec<String>) {
        let fake = Fake::new(answers);
        let operation = Operation::parse(tool, object(arguments)).unwrap();
        let outcome = operation.perform(&fake);
        assert!(fake.answers.into_inner().unwrap().is_empty());
        (outcome, fake.requests.into_inner().unwrap())
    }

    fn app(version: u32, state: &str) -> Value {
        json!({ "name": "shop", "path": "/apps/shop/", "state": state, "version": version, "problem": null })
    }

    fn revision_2() -> Value {
        json!({
            "version": 2,
            "live": false,
            "deployed_at": "2026-12-29T04:47:06Z",
            "live_at": "2026-12-29T04:47:06Z",
            "entry": "main.luau",
            "apis": null,
            "files": [{ "path": "main.luau", "bytes": 3 }],
        })
    }

    fn archive() -> String {
        STANDARD.encode([0x1f, 0x8b, 8, 0])
    }

    fn problem(tool: &str, arguments: Value) -> String {
        match Operation::parse(tool, object(arguments.clone())) {
            Err(NotCalled::Invalid(problem)) => problem,
            other => panic!("{tool} {arguments}: {other:?}"),
        }
    }

    #[test]
    fn reads_give_the_json_of_the_api() {
        let name = json!({ "name": "shop" });
        let revision = json!({ "name": "shop", "version": 2 });
        let logs = json!({ "name": "shop", "limit": 2 });
        let cases = [
            ("list_apps", json!({}), "/api/apps", json!({ "apps": [] })),
            ("get_app", name.clone(), "/api/apps/shop", app(3, "failed")),
            (
                "list_revisions",
                name.clone(),
                "/api/apps/shop/deployments",
                json!({ "deployments": [] }),
            ),
            (
                "get_revision",
                revision,
                "/api/apps/shop/deployments/2",
                revision_2(),
            ),
            (
                "read_logs",
                name,
                "/api/apps/shop/logs",
                json!({ "logs": [] }),
            ),
            (
                "read_logs",
                logs,
                "/api/apps/shop/logs?limit=2",
                json!({ "logs": [] }),
            ),
        ];
        for (tool, arguments, path, answer) in cases {
            let (outcome, requests) = call(tool, arguments, [Ok((200, answer.clone()))]);
            assert_eq!(outcome, Ok(answer), "{tool}");
            assert_eq!(requests, [format!("GET {path}")]);
        }
    }

    #[test]
    fn the_platform_has_its_health_and_capabilities() {
        let health = json!({ "status": "degraded", "database": "failed" });
        let capabilities = json!({ "operations": [], "server_version": "1" });
        let answers = [Ok((200, health.clone())), Ok((200, capabilities.clone()))];
        let (outcome, requests) = call("platform_info", json!({}), answers);
        let expected = json!({ "health": health, "capabilities": capabilities });
        assert_eq!(outcome, Ok(expected));
        assert_eq!(requests, ["GET /api/health", "GET /api/capabilities"]);
    }

    #[test]
    fn a_change_gives_the_app_as_it_is_live_afterwards() {
        let arguments = json!({ "name": "shop", "archive_base64": archive() });
        let answers = [Ok((201, app(4, "running"))), Ok((200, app(4, "running")))];
        let (outcome, requests) = call("deploy_app", arguments, answers);
        assert_eq!(outcome, Ok(app(4, "running")));
        assert_eq!(
            requests,
            ["UPLOAD /api/apps/shop/deployments 4", "GET /api/apps/shop"]
        );

        let arguments = json!({ "name": "shop", "version": 2 });
        let answers = [Ok((200, app(2, "running"))), Ok((200, app(2, "running")))];
        let (outcome, requests) = call("rollback_app", arguments, answers);
        assert_eq!(outcome, Ok(app(2, "running")));
        assert_eq!(
            requests,
            [
                r#"POST /api/apps/shop/rollback {"version":2}"#,
                "GET /api/apps/shop"
            ]
        );
    }

    #[test]
    fn a_change_that_is_not_live_afterwards_is_an_error() {
        let arguments = || json!({ "name": "shop", "version": 2 });
        let afterwards = [
            Ok((200, app(5, "running"))),
            Ok((200, app(2, "failed"))),
            Ok((200, app(2, SECRET))),
            Ok((200, app(0, "running"))),
            Ok((
                200,
                json!({ "name": "blog", "state": "running", "version": 2 }),
            )),
            Ok((200, json!({ "error": SECRET }))),
            Ok((401, Value::Null)),
            Err("no answer".to_owned()),
        ];
        for after in afterwards {
            let answers = [Ok((200, app(2, "running"))), after];
            let problem = call("rollback_app", arguments(), answers).0.unwrap_err();
            assert!(problem.contains("confirmed version 2"), "{problem}");
            assert!(problem.contains("Do not repeat"), "{problem}");
            assert!(!problem.contains(SECRET), "{problem}");
        }
    }

    #[test]
    fn a_change_without_a_confirmation_is_unknown_and_not_repeated() {
        let unconfirmed = [
            Err("no answer of the server arrived".to_owned()),
            Ok((500, Value::Null)),
            Ok((502, Value::Null)),
            Ok((504, Value::Null)),
            Ok((204, Value::Null)),
            Ok((200, Value::Null)),
            Ok((
                200,
                json!({ "name": "blog", "state": "running", "version": 2 }),
            )),
            Ok((200, json!({ "name": "shop", "version": 2 }))),
            Ok((200, app(2, "failed"))),
            Ok((200, app(0, "running"))),
            Ok((200, app(3, "running"))),
        ];
        for answer in unconfirmed {
            let arguments = json!({ "name": "shop", "version": 2 });
            // `call` fails if there is a second request.
            let problem = call("rollback_app", arguments, [answer]).0.unwrap_err();
            assert!(problem.contains(LOOK_FIRST), "{problem}");
        }
    }

    #[test]
    fn unrelated_json_is_refused_even_with_the_expected_status() {
        let health = json!({ "status": "ok" });
        let name = json!({ "name": "shop" });
        let revision = json!({ "name": "shop", "version": 2 });
        let deployment = json!({ "name": "shop", "archive_base64": archive() });
        let cases = [
            ("platform_info", json!({}), vec![], 200),
            ("platform_info", json!({}), vec![Ok((200, health))], 200),
            ("list_apps", json!({}), vec![], 200),
            ("get_app", name.clone(), vec![], 200),
            ("list_revisions", name.clone(), vec![], 200),
            ("get_revision", revision.clone(), vec![], 200),
            ("read_logs", name, vec![], 200),
            ("deploy_app", deployment, vec![], 201),
            ("rollback_app", revision, vec![], 200),
        ];
        for (tool, arguments, mut answers, status) in cases {
            answers.push(Ok((status, json!({ "error": "private" }))));
            let problem = call(tool, arguments, answers).0.unwrap_err();
            let start = format!("HTTP {status}, but");
            assert!(problem.starts_with(&start), "{tool}: {problem}");
            assert!(!problem.contains("private"), "{tool}: {problem}");
        }
    }

    #[test]
    fn answers_about_another_app_or_version_are_refused() {
        let mut other_version = revision_2();
        other_version["version"] = json!(3);
        let other_app = json!({ "name": "blog", "state": "running", "version": 2 });
        for (tool, answer) in [
            ("get_app", other_app),
            ("get_app", app(0, "running")),
            ("get_app", json!({ "name": "shop", "version": 2 })),
            ("get_revision", other_version),
            ("get_revision", json!({ "version": 2 })),
            ("get_revision", app(2, "running")),
        ] {
            let arguments = match tool {
                "get_app" => json!({ "name": "shop" }),
                _ => json!({ "name": "shop", "version": 2 }),
            };
            let problem = call(tool, arguments, [Ok((200, answer))]).0.unwrap_err();
            assert!(problem.starts_with("HTTP 200, but"), "{tool}: {problem}");
        }
    }

    #[test]
    fn only_a_refused_rollback_names_a_replaced_tag() {
        let refused = |tool, arguments| {
            let answer = Ok((409, json!({ "error": SECRET })));
            let problem = call(tool, arguments, [answer]).0.unwrap_err();
            assert!(problem.starts_with("HTTP 409: "), "{problem}");
            for text in [
                "needs a grant",
                "secrets cannot be read",
                "Nothing has changed",
            ] {
                assert!(problem.contains(text), "{text}: {problem}");
            }
            assert!(!problem.contains(SECRET), "{problem}");
            problem
        };
        let rollback = refused("rollback_app", json!({ "name": "shop", "version": 2 }));
        assert!(rollback.contains("the tag of its release has other content now"));
        assert!(rollback.contains("check the source of its releases"));

        let arguments = json!({ "name": "shop", "archive_base64": archive() });
        let deployment = refused("deploy_app", arguments);
        assert!(!deployment.contains("tag") && !deployment.contains("release"));
    }

    #[test]
    fn refusals_have_the_status_and_nothing_that_the_server_wrote() {
        let body = json!({ "error": SECRET });
        for status in [302, 400, 401, 403, 404, 405, 408, 409, 413, 418, 422, 503] {
            let arguments = json!({ "name": "shop", "archive_base64": archive() });
            let (outcome, _) = call("deploy_app", arguments, [Ok((status, body.clone()))]);
            let problem = outcome.unwrap_err();
            assert!(
                problem.starts_with(&format!("HTTP {status}: ")),
                "{problem}"
            );
            assert!(!problem.contains(SECRET) && !problem.contains(LOOK_FIRST));
        }
        for status in [200, 204, 401, 404, 500, 502, 503, 504, 599] {
            let arguments = json!({ "name": "shop" });
            let (outcome, _) = call("get_app", arguments, [Ok((status, body.clone()))]);
            let problem = outcome.unwrap_err();
            assert!(problem.starts_with(&format!("HTTP {status}")), "{problem}");
            assert!(!problem.contains(SECRET), "{problem}");
        }
    }

    #[test]
    fn arguments_that_are_not_valid_are_refused_without_their_value() {
        let long = "a".repeat(LONGEST_NAME + 1);
        let names = [
            json!(null),
            json!(1),
            json!(""),
            json!("-shop"),
            json!("shop-"),
            json!("Shop"),
            json!("shop\n"),
            json!("../apps"),
            json!("shop/access"),
            json!("shop?limit=1"),
            json!("https://example.com"),
            json!(long),
        ];
        let tools = [
            "get_app",
            "list_revisions",
            "get_revision",
            "read_logs",
            "deploy_app",
            "rollback_app",
        ];
        for tool in tools {
            assert!(problem(tool, json!({})).starts_with("`name`"));
            for name in &names {
                assert!(problem(tool, json!({ "name": name })).starts_with("`name`"));
            }
        }
        for version in [
            json!(null),
            json!(0),
            json!(-1),
            json!(1.5),
            json!("1"),
            json!(1_u64 << 32),
        ] {
            let arguments = json!({ "name": "shop", "version": version });
            assert!(problem("rollback_app", arguments.clone()).starts_with("`version`"));
            assert!(problem("get_revision", arguments).starts_with("`version`"));
        }
        for limit in [json!(null), json!(0), json!(101), json!("5"), json!(true)] {
            let arguments = json!({ "name": "shop", "limit": limit });
            assert!(problem("read_logs", arguments).starts_with("`limit`"));
        }
        for archive in [
            json!(null),
            json!([1]),
            json!(""),
            json!("main"),
            json!("/home/me/app.tar.gz"),
            json!("https://example.com/a.tar.gz"),
            json!(format!("{}\n", archive())),
            json!(SECRET),
        ] {
            let arguments = json!({ "name": "shop", "archive_base64": archive });
            let problem = problem("deploy_app", arguments);
            assert!(problem.starts_with("`archive_base64`"), "{problem}");
            assert!(!problem.contains(SECRET) && !problem.contains("/home"));
        }
    }

    #[test]
    fn unknown_fields_and_tools_are_refused() {
        for (tool, arguments) in [
            ("platform_info", json!({ "url": SECRET })),
            ("list_apps", json!({ "name": "shop" })),
            ("get_app", json!({ "name": "shop", SECRET: 1 })),
            ("read_logs", json!({ "name": "shop", "token": SECRET })),
            (
                "deploy_app",
                json!({ "name": "shop", "archive_base64": archive(), "path": SECRET }),
            ),
        ] {
            let problem = problem(tool, arguments);
            assert!(problem.starts_with("there is a field"), "{problem}");
            assert!(!problem.contains(SECRET), "{problem}");
        }
        let unknown = Operation::parse("delete_app", object(json!({ "name": "shop" })));
        assert_eq!(unknown, Err(NotCalled::UnknownTool));
    }

    #[test]
    fn an_archive_can_be_as_large_as_the_server_takes() {
        let deploy = |size: usize| {
            let mut archive = vec![0; size];
            archive[..GZIP.len()].copy_from_slice(&GZIP);
            let text = STANDARD.encode(archive);
            Operation::parse(
                "deploy_app",
                object(json!({ "name": "shop", "archive_base64": text })),
            )
        };
        assert!(deploy(LARGEST_ARCHIVE).is_ok());
        for size in [LARGEST_ARCHIVE + 1, LARGEST_ARCHIVE + 3] {
            let Err(NotCalled::Invalid(problem)) = deploy(size) else {
                panic!("{size} bytes are taken");
            };
            assert!(problem.starts_with("the archive has more than 8 MiB"));
        }
    }
}
