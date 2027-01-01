//! The commands with which operators reach a server through its API.
//!
//! No error repeats an argument that can be a secret by mistake, what came on stdin, or anything that the server says.

mod answer;
mod archive;

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    iter,
    path::PathBuf,
};

use neocloud_client::Client;
use serde_json::{Map, Value, json};
use url::form_urlencoded;

use crate::{
    Command,
    app::{Name, Version},
    github::{self, Source},
    is_flag, logs,
    manifest::{LONGEST_VAR, is_var_name},
};

/// Each with what comes behind it.
const COMMANDS: [(&str, &str); 14] = [
    ("list", ""),
    ("status", " NAME"),
    ("deploy", " NAME FOLDER_OR_TGZ"),
    ("history", " NAME"),
    ("logs", " NAME [--limit N]"),
    ("access", " NAME"),
    ("setting", " NAME KEY"),
    ("secret", " NAME KEY"),
    ("unset", " NAME KEY"),
    ("rollback", " NAME VERSION"),
    ("remove", " NAME --yes"),
    (
        "source",
        " NAME [OWNER/REPO ASSET [--pin TAG] [--automatic] [--resume]]",
    ),
    ("sync", " NAME [OWNER/REPO ASSET TAG FILE]"),
    ("promote", " NAME"),
];
const SERVER: &str = "--server";
const LIMIT: &str = "--limit";
const YES: &str = "--yes";
const PIN: &str = "--pin";
const AUTOMATIC: &str = "--automatic";
const RESUME: &str = "--resume";

/// In bytes. One that names every capability is far smaller.
const LARGEST_APPROVAL: usize = 64 << 10;
const APPROVAL_FIELDS: [&str; 5] = ["repository", "asset", "tag", "sha256", "grant"];

#[derive(Debug, PartialEq)]
pub struct Call {
    /// Instead of the one in the environment.
    server: Option<String>,
    operation: Operation,
}

#[derive(Debug, PartialEq)]
enum Operation {
    List,
    App(Name, Action),
}

#[derive(Debug, PartialEq)]
enum Action {
    Status,
    /// With a folder or a `.tar.gz`.
    Deploy(PathBuf),
    History,
    Logs(Option<usize>),
    Access,
    /// The value comes on stdin.
    Set {
        /// Of the body: `settings` or `secrets`.
        field: &'static str,
        key: String,
    },
    Unset(String),
    RollBack(Version),
    Remove,
    Source,
    /// With the body.
    SetSource(Value),
    Sync,
    /// With the query that names the release, and its file.
    Push(String, PathBuf),
    /// The approval comes on stdin.
    Promote,
}

/// With a path, and what is sent there.
#[cfg_attr(test, derive(Debug, PartialEq))]
enum Request {
    Get(String),
    Delete(String),
    Post(String, Value),
    Upload(String, Vec<u8>),
}

/// Whether [`parse`] is for a command line that starts with this.
pub fn is_command(first: &OsStr) -> bool {
    first == SERVER || is_joined_server(first) || COMMANDS.iter().any(|(name, _)| first == *name)
}

/// As in `--server=URL`, which is not the way to write it.
fn is_joined_server(argument: &OsStr) -> bool {
    argument.as_encoded_bytes().starts_with(b"--server=")
}

/// `first` is such that [`is_command`] is true for it.
pub fn parse(
    first: OsString,
    arguments: impl Iterator<Item = OsString>,
) -> Result<Command, String> {
    let arguments = iter::once(first).chain(arguments).collect::<Vec<_>>();
    if let Some(command) = arguments.iter().find_map(|it| Command::of_flag(it)) {
        return Ok(command);
    }
    let mut arguments = arguments.into_iter().peekable();
    if arguments
        .peek()
        .is_some_and(|first| is_joined_server(first))
    {
        return Err("write the address as `--server URL`".to_owned());
    }
    let mut server = None;
    if arguments.next_if(|first| first == SERVER).is_some() {
        let url = arguments.next().filter(|url| !is_flag(url));
        let url = url.and_then(|url| url.into_string().ok());
        server = Some(url.ok_or("--server needs a URL")?);
    }
    let command = arguments.next().ok_or("no command is named")?;
    let (command, form) = COMMANDS
        .into_iter()
        .find(|(name, _)| command == *name)
        .ok_or("--server comes before a command for a server, such as `list`")?;
    let operation = Operation::parse(command, form, arguments)?;
    Ok(Command::Operate(Call { server, operation }))
}

/// What is behind a command.
#[derive(Default)]
struct Words {
    places: Vec<OsString>,
    /// With an empty value for those that take none.
    options: BTreeMap<&'static str, OsString>,
}

impl Words {
    fn read(command: &str, mut arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let known: &[&'static str] = match command {
            "logs" => &[LIMIT],
            "remove" => &[YES],
            "source" => &[PIN, AUTOMATIC, RESUME],
            _ => &[],
        };
        let mut words = Self::default();
        while let Some(argument) = arguments.next() {
            if !is_flag(&argument) {
                words.places.push(argument);
                continue;
            }
            if argument == SERVER || is_joined_server(&argument) {
                return Err("--server comes before the command".to_owned());
            }
            let option = known.iter().copied().find(|known| argument == *known);
            let option = option.ok_or_else(|| format!("`{command}` has no such option"))?;
            let value = if matches!(option, LIMIT | PIN) {
                let value = arguments.next().filter(|value| !is_flag(value));
                value.ok_or_else(|| format!("{option} needs a value"))?
            } else {
                OsString::new()
            };
            if words.options.insert(option, value).is_some() {
                return Err(format!("{option} is there twice"));
            }
        }
        Ok(words)
    }

    /// The value of an option that is there.
    fn value(&self, option: &str) -> Result<Option<&str>, String> {
        self.options
            .get(option)
            .map(|value| text(value))
            .transpose()
    }
}

impl Operation {
    /// `form` is the one in [`COMMANDS`].
    fn parse(
        command: &str,
        form: &str,
        arguments: impl Iterator<Item = OsString>,
    ) -> Result<Self, String> {
        let words = Words::read(command, arguments)?;
        let wrong = || format!("write it as `neocloud {command}{form}`");
        let Some((app, rest)) = words.places.split_first() else {
            return if command == "list" {
                Ok(Self::List)
            } else {
                Err(wrong())
            };
        };
        let action = match (command, rest) {
            ("status", []) => Action::Status,
            ("deploy", [path]) => Action::Deploy(path.into()),
            ("history", []) => Action::History,
            ("logs", []) => Action::Logs(words.value(LIMIT)?.map(limit).transpose()?),
            ("access", []) => Action::Access,
            ("setting", [key]) => Action::Set {
                field: "settings",
                key: setting_name(key)?,
            },
            ("secret", [key]) => Action::Set {
                field: "secrets",
                key: setting_name(key)?,
            },
            ("unset", [key]) => Action::Unset(setting_name(key)?),
            ("rollback", [version]) => Action::RollBack(version_of(version)?),
            ("remove", []) if words.options.contains_key(YES) => Action::Remove,
            ("remove", []) => {
                return Err(
                    "`remove` deletes the app with all its versions: confirm it with --yes"
                        .to_owned(),
                );
            }
            ("source", []) if words.options.is_empty() => Action::Source,
            ("source", [repository, asset]) => {
                let source = Source::new(text(repository)?, text(asset)?)?;
                let pinned = words.value(PIN)?.map(checked_tag).transpose()?;
                Action::SetSource(json!({
                    "repository": source.repository(),
                    "asset": source.asset(),
                    "automatic": words.options.contains_key(AUTOMATIC),
                    "pinned": pinned,
                    "resume": words.options.contains_key(RESUME),
                }))
            }
            ("sync", []) => Action::Sync,
            ("sync", [repository, asset, tag, file]) => {
                let source = Source::new(text(repository)?, text(asset)?)?;
                let query = form_urlencoded::Serializer::new(String::new())
                    .append_pair("repository", &source.repository())
                    .append_pair("asset", source.asset())
                    .append_pair("tag", checked_tag(text(tag)?)?)
                    .finish();
                Action::Push(query, file.into())
            }
            ("promote", []) => Action::Promote,
            _ => return Err(wrong()),
        };
        // Not with the text of this error, which repeats the name.
        let app = Name::new(text(app)?).map_err(
            |_| "NAME is no name for an app: it takes `a` to `z`, `0` to `9` and `-` between them",
        )?;
        Ok(Self::App(app, action))
    }

    fn request(&self, stdin: impl Read) -> Result<Request, String> {
        let Self::App(name, action) = self else {
            return Ok(Request::Get("/api/apps".to_owned()));
        };
        let at = |rest: &str| format!("/api/apps/{name}{rest}");
        Ok(match action {
            Action::Status => Request::Get(at("")),
            Action::Deploy(path) => {
                Request::Upload(at("/deployments"), archive::to_deploy(name, path)?)
            }
            Action::History => Request::Get(at("/deployments")),
            Action::Logs(None) => Request::Get(at("/logs")),
            Action::Logs(Some(limit)) => Request::Get(at(&format!("/logs?limit={limit}"))),
            Action::Access => Request::Get(at("/access")),
            Action::Set { field, key } => {
                let value = read_text(stdin, LONGEST_VAR)?;
                let body = json!({ (*field): { (key.as_str()): value } });
                Request::Post(at("/access"), body)
            }
            // This also removes a secret.
            Action::Unset(key) => {
                let body = json!({ "settings": { (key.as_str()): null } });
                Request::Post(at("/access"), body)
            }
            Action::RollBack(version) => {
                let body = json!({ "version": version.number() });
                Request::Post(at("/rollback"), body)
            }
            Action::Remove => Request::Delete(at("")),
            Action::Source => Request::Get(at("/source")),
            Action::SetSource(body) => Request::Post(at("/source"), body.clone()),
            // The server fetches the release only if the body is empty.
            Action::Sync => Request::Upload(at("/sync"), Vec::new()),
            Action::Push(query, file) => {
                Request::Upload(at(&format!("/sync?{query}")), archive::read(name, file)?)
            }
            Action::Promote => {
                let body = approval(&read_text(stdin, LARGEST_APPROVAL)?)?;
                Request::Post(at("/promote"), body)
            }
        })
    }

    fn is_change(&self) -> bool {
        let Self::App(_, action) = self else {
            return false;
        };
        !matches!(
            action,
            Action::Status | Action::History | Action::Logs(_) | Action::Access | Action::Source
        )
    }

    /// Gives the line to print for the answer to `request`.
    fn result(&self, request: &Request, status: u16, answer: &Value) -> Result<String, String> {
        let line = answer::check(self, status, answer)?;
        if let (Self::App(_, Action::Promote), Request::Post(_, approval)) = (self, request) {
            answer::check_promotion(self, approval, answer)?;
        }
        Ok(line)
    }

    /// Fails if not all of the line arrives, because scripts rely on it after a success.
    fn print(&self, line: &str, mut output: impl Write) -> Result<(), String> {
        let written = writeln!(output, "{line}").and_then(|()| output.flush());
        written.map_err(|error| {
            let problem = format!("the result cannot be written to stdout: {error}");
            answer::with_doubt(self, &problem)
        })
    }
}

impl Request {
    fn send(&self, client: &Client) -> Result<(u16, Value), String> {
        match self {
            Self::Get(path) => client.get(path),
            Self::Delete(path) => client.delete(path),
            Self::Post(path, body) => client.post(path, body),
            Self::Upload(path, archive) => client.upload(path, archive),
        }
    }
}

impl Call {
    /// Writes the answer to `output` as one line of JSON.
    pub fn run(&self, output: impl Write) -> Result<(), String> {
        let client = Client::from_env(self.server.as_deref())?;
        let request = self.operation.request(io::stdin().lock())?;
        let (status, answer) = request.send(&client)?;
        let line = self.operation.result(&request, status, &answer)?;
        self.operation.print(&line, output)
    }
}

fn text(argument: &OsStr) -> Result<&str, String> {
    argument
        .to_str()
        .ok_or_else(|| "an argument is not UTF-8".to_owned())
}

fn limit(text: &str) -> Result<usize, String> {
    let most = logs::MOST_ENTRIES;
    let limit = text.parse::<usize>().ok();
    let limit = limit.filter(|limit| (1..=most).contains(limit));
    limit.ok_or_else(|| format!("{LIMIT} takes a whole number from 1 to {most}"))
}

/// The error does not repeat it, because it can be `KEY=VALUE`.
fn setting_name(argument: &OsStr) -> Result<String, String> {
    let name = argument.to_str().filter(|name| is_var_name(name));
    let name = name.ok_or("KEY takes up to 64 English letters, digits and `_`, and no digit first. Its value comes on stdin")?;
    Ok(name.to_owned())
}

fn version_of(argument: &OsStr) -> Result<Version, String> {
    let number = argument.to_str().and_then(|text| text.parse().ok());
    number
        .and_then(Version::new)
        .ok_or_else(|| "VERSION is a whole number from 1".to_owned())
}

fn checked_tag(tag: &str) -> Result<&str, String> {
    if !github::is_tag(tag) {
        return Err(github::UNUSABLE_TAG.to_owned());
    }
    Ok(tag)
}

/// All of it as it is, also a line break at its end.
fn read_text(input: impl Read, most: usize) -> Result<String, String> {
    let mut content = Vec::new();
    // One more byte shows that it is too large.
    let read = input.take(most as u64 + 1).read_to_end(&mut content);
    read.map_err(|_| "stdin cannot be read")?;
    if content.len() > most {
        return Err(format!("stdin has more than {most} bytes"));
    }
    String::from_utf8(content).map_err(|_| "stdin is not UTF-8".to_owned())
}

/// The server checks what the fields have.
fn approval(text: &str) -> Result<Value, String> {
    let fields = serde_json::from_str::<Map<String, Value>>(text).ok();
    let fields = fields.filter(|fields| {
        fields.len() == APPROVAL_FIELDS.len()
            && APPROVAL_FIELDS
                .iter()
                .all(|name| fields.contains_key(*name))
    });
    fields.map(Value::Object).ok_or_else(|| {
        "stdin has to be a JSON object with exactly `repository`, `asset`, `tag`, `sha256` and `grant`"
            .to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_line(line: &str) -> Result<Command, String> {
        let mut words = line.split_whitespace().map(OsString::from);
        let first = words.next().unwrap();
        assert!(is_command(&first), "{line}");
        parse(first, words)
    }

    fn call(line: &str) -> Call {
        match parse_line(line) {
            Ok(Command::Operate(call)) => call,
            other => panic!("{line}: {other:?}"),
        }
    }

    fn request(line: &str, stdin: &[u8]) -> Result<Request, String> {
        call(line).operation.request(stdin)
    }

    #[test]
    fn each_command_makes_one_request() {
        let get = |path: &str| Request::Get(path.to_owned());
        let post = |path: &str, body| Request::Post(path.to_owned(), body);
        let source = |automatic: bool, pinned: Option<&str>, resume: bool| {
            json!({
                "repository": "a/shop", "asset": "shop.tar.gz",
                "automatic": automatic, "pinned": pinned, "resume": resume,
            })
        };
        for (line, expected) in [
            ("list", get("/api/apps")),
            ("status shop", get("/api/apps/shop")),
            ("history shop", get("/api/apps/shop/deployments")),
            ("logs shop", get("/api/apps/shop/logs")),
            ("logs --limit 5 shop", get("/api/apps/shop/logs?limit=5")),
            ("access shop", get("/api/apps/shop/access")),
            (
                "unset shop MODE",
                post(
                    "/api/apps/shop/access",
                    json!({ "settings": { "MODE": null } }),
                ),
            ),
            (
                "rollback shop 3",
                post("/api/apps/shop/rollback", json!({ "version": 3 })),
            ),
            (
                "remove shop --yes",
                Request::Delete("/api/apps/shop".to_owned()),
            ),
            ("source shop", get("/api/apps/shop/source")),
            (
                "source shop a/shop shop.tar.gz",
                post("/api/apps/shop/source", source(false, None, false)),
            ),
            (
                "source shop a/shop shop.tar.gz --pin v1 --automatic --resume",
                post("/api/apps/shop/source", source(true, Some("v1"), true)),
            ),
            (
                "sync shop",
                Request::Upload("/api/apps/shop/sync".to_owned(), Vec::new()),
            ),
        ] {
            assert_eq!(request(line, b""), Ok(expected), "{line}");
        }
    }

    #[test]
    fn a_value_is_sent_as_it_is() {
        let value = "  a\"b\\\u{fc}\r\n\n";
        for (command, field) in [("setting", "settings"), ("secret", "secrets")] {
            let line = format!("{command} shop API_KEY");
            let body = json!({ (field): { "API_KEY": value } });
            let expected = Request::Post("/api/apps/shop/access".to_owned(), body);
            let made = request(&line, value.as_bytes());
            assert_eq!(made, Ok(expected));
            assert!(request(&line, b"\xff").is_err());
            assert!(request(&line, &[b'a'; LONGEST_VAR]).is_ok());
            assert!(request(&line, &[b'a'; LONGEST_VAR + 1]).is_err());
        }
    }

    #[test]
    fn an_approval_has_exactly_its_fields() {
        let good = json!({
            "repository": "a/shop", "asset": "shop.tar.gz",
            "tag": "v1", "sha256": "0a", "grant": ["@neocloud/http"],
        });
        let made = request("promote shop", good.to_string().as_bytes());
        let expected = Request::Post("/api/apps/shop/promote".to_owned(), good.clone());
        assert_eq!(made, Ok(expected));
        let mut more = good.clone();
        more["pears"] = json!(1);
        let mut less = good;
        less.as_object_mut().unwrap().remove("grant");
        for body in [
            "".to_owned(),
            "pears".to_owned(),
            "[]".to_owned(),
            more.to_string(),
            less.to_string(),
        ] {
            let problem = request("promote shop", body.as_bytes()).unwrap_err();
            assert!(!problem.contains("pears"), "{problem}");
        }
    }

    #[test]
    fn a_promotion_makes_the_approved_release_live() {
        let approval = json!({
            "repository": "a/shop", "asset": "shop.tar.gz",
            "tag": "v1", "sha256": "0a", "grant": [],
        });
        let answer = json!({
            "repository": "a/shop", "asset": "shop.tar.gz", "pinned": null,
            "automatic": false, "paused": false, "live": "v1",
            "candidate": null, "problem": null,
        });
        let promote = call("promote shop").operation;
        let request = promote.request(approval.to_string().as_bytes()).unwrap();
        let line = promote.result(&request, 200, &answer);
        assert_eq!(line, Ok(answer.to_string()));
        for (field, other) in [
            ("repository", "a/pears"),
            ("asset", "pears.tar.gz"),
            ("live", "pears"),
        ] {
            let mut answer = answer.clone();
            answer[field] = json!(other);
            let problem = promote.result(&request, 200, &answer).unwrap_err();
            assert!(problem.contains("unexpected result"), "{problem}");
            assert!(problem.contains("may have been made"), "{problem}");
            assert!(!problem.contains("pears"), "{problem}");
        }
    }

    #[test]
    fn a_release_that_is_sent_is_named_in_the_query() {
        let call = call("sync shop a/shop shop.tar.gz v1+2 shop.tgz");
        let query = "repository=a%2Fshop&asset=shop.tar.gz&tag=v1%2B2".to_owned();
        let expected = Action::Push(query, "shop.tgz".into());
        let name = Name::new("shop").unwrap();
        assert_eq!(call.operation, Operation::App(name, expected));
    }

    #[test]
    fn the_server_comes_before_the_command() {
        assert_eq!(call("list").server, None);
        let call = call("--server https://example.com list");
        assert_eq!(call.server.as_deref(), Some("https://example.com"));
        for line in [
            "--server --help",
            "list -h",
            "--server a secret shop A --help",
        ] {
            assert_eq!(parse_line(line), Ok(Command::Help), "{line}");
        }
    }

    #[test]
    fn wrong_lines_are_refused_without_repeating_them() {
        for line in [
            "--server",
            "--server --pears list",
            "--server=https://pears@example.com list",
            "--server pears",
            "--server pears serve",
            "list pears",
            "list --server pears",
            "status",
            "status PEARS!pears",
            "status shop pears",
            "deploy shop",
            "logs shop --limit",
            "logs shop --limit 0",
            "logs shop --limit 101",
            "logs shop --limit pears",
            "logs shop --limit 1 --limit 2",
            "secret shop",
            "secret shop KEY pears",
            "secret shop KEY=pears",
            "secret shop KEY --pears",
            "secret shop KEY --value=pears",
            "rollback shop 0",
            "rollback shop -1",
            "rollback shop pears",
            "remove shop",
            "source shop a/shop",
            "source shop --automatic",
            "source shop pears shop.tar.gz",
            "source shop a/shop pears",
            "source shop a/shop shop.tar.gz --pin",
            "source shop a/shop shop.tar.gz --pin pears/",
            "sync shop a/shop shop.tar.gz v1",
            "sync shop a/shop shop.tar.gz pears/ file",
            "promote shop pears",
        ] {
            let problem = parse_line(line).expect_err(line);
            assert!(!problem.contains("pears"), "{line}: {problem}");
        }
        assert!(parse_line("remove shop").unwrap_err().contains("--yes"));
    }

    /// Takes `room` bytes. Like a buffer, it can also fail only once it is flushed.
    struct Output {
        room: usize,
        flushes: bool,
        written: Vec<u8>,
        flushed: bool,
    }

    impl Output {
        fn new(room: usize, flushes: bool) -> Self {
            Self {
                room,
                flushes,
                written: Vec::new(),
                flushed: false,
            }
        }
    }

    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let taken = bytes.len().min(self.room - self.written.len());
            if taken == 0 && !bytes.is_empty() {
                return Err(io::Error::other("no room"));
            }
            self.written.extend_from_slice(&bytes[..taken]);
            Ok(taken)
        }

        fn flush(&mut self) -> io::Result<()> {
            if !self.flushes {
                return Err(io::Error::other("no flush"));
            }
            self.flushed = true;
            Ok(())
        }
    }

    #[test]
    fn a_result_is_one_line_that_is_flushed() {
        let mut output = Output::new(100, true);
        let printed = call("list").operation.print(r#"{"apps":[]}"#, &mut output);
        assert_eq!(printed, Ok(()));
        assert_eq!(output.written, b"{\"apps\":[]}\n");
        assert!(output.flushed);
    }

    #[test]
    fn a_result_that_cannot_be_written_is_a_failure() {
        let line = r#"{"apps":[]}"#;
        for (room, flushes, reason) in [
            (0, true, "no room"),
            (5, true, "no room"),
            // All but the line break.
            (line.len(), true, "no room"),
            (100, false, "no flush"),
        ] {
            let print = |command: &str| {
                let output = Output::new(room, flushes);
                call(command).operation.print(line, output).unwrap_err()
            };
            let problem = format!("the result cannot be written to stdout: {reason}");
            for command in [
                "list",
                "status shop",
                "history shop",
                "logs shop",
                "access shop",
                "source shop",
            ] {
                assert_eq!(print(command), problem, "{command}");
            }
            let unsure = format!(
                "{problem}\nThe change may have been made: look at what the server has before you send it again"
            );
            for command in [
                "deploy shop folder",
                "setting shop MODE",
                "secret shop KEY",
                "unset shop MODE",
                "rollback shop 1",
                "remove shop --yes",
                "source shop a/shop shop.tar.gz",
                "sync shop",
                "sync shop a/shop shop.tar.gz v1 file",
                "promote shop",
            ] {
                assert_eq!(print(command), unsure, "{command}");
            }
        }
    }
}
