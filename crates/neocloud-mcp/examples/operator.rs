//! A whole MCP client for `neocloud mcp`, on the official SDK: it starts the server as an assistant would, does one operation, and ends.
//!
//! The answer is JSON on stdout. Anything else is on stderr, with status 1. http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-mcp.html shows it at work.

use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    process::ExitCode,
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use rmcp::{
    RoleClient, ServiceError,
    model::{CallToolRequestParams, ErrorCode, JsonObject},
    serve_client,
    service::RunningService,
    transport::TokioChildProcess,
};
use serde_json::{Value, json};
use tokio::{process::Command, time::timeout};

const USAGE: &str = "\
usage: operator tools
       operator platform_info
       operator list_apps
       operator get_app NAME
       operator list_revisions NAME
       operator get_revision NAME VERSION
       operator read_logs NAME [LIMIT]
       operator deploy_app NAME FILE
       operator rollback_app NAME VERSION

environment:
  NEOCLOUD_BIN        the program that is started with `mcp`, by default neocloud
  NEOCLOUD_URL        the URL of the server, for that program
  NEOCLOUD_API_TOKEN  the token of the server, for that program";

const PROGRAM_VARIABLE: &str = "NEOCLOUD_BIN";
const TOKEN_VARIABLE: &str = "NEOCLOUD_API_TOKEN";

/// What the server takes as an upload.
const LARGEST_ARCHIVE: u64 = 8 << 20;
/// Longer than any name. Whether it is one is for the server to say.
const LONGEST_NAME: usize = 256;
/// How many characters of a refusal are shown.
const LONGEST_REFUSAL: usize = 4096;

const TIME_TO_START: Duration = Duration::from_secs(30);
/// More than `neocloud mcp` takes for the two requests of a tool, so that it is the one to say what is known. A change can take minutes.
const TIME_TO_ANSWER: Duration = Duration::from_secs(21 * 60);
const TIME_TO_END: Duration = Duration::from_secs(10);

type Client = RunningService<RoleClient, ()>;

fn main() -> ExitCode {
    let written = run().and_then(|answer| {
        writeln!(io::stdout(), "{answer}").map_err(|error| format!("cannot write: {error}"))
    });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            // Nobody is left to tell if this fails.
            let _ = writeln!(io::stderr(), "operator: {problem}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let operation = Operation::parse(env::args_os().skip(1).map(|argument| {
        // An argument can be a token in the wrong place, so no problem repeats one.
        argument
            .into_string()
            .map_err(|_| "an argument is not UTF-8".to_owned())
    }))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start: {error}"))?;
    runtime.block_on(async {
        let mut client = connect().await?;
        let answer = operation.ask(&client).await;
        // Closes stdin of the server and waits for its end. What it answered counts, however it ends.
        let _ = client.close_with_timeout(TIME_TO_END).await;
        answer
    })
}

/// The server gets its URL and token from the environment of this program.
async fn connect() -> Result<Client, String> {
    let program = env::var_os(PROGRAM_VARIABLE).filter(|program| !program.is_empty());
    let mut command = Command::new(program.unwrap_or_else(|| "neocloud".into()));
    command.arg("mcp");
    let transport = TokioChildProcess::new(command).map_err(|error| {
        format!("cannot start `neocloud mcp`: {error}. {PROGRAM_VARIABLE} can name the program")
    })?;
    // The errors of the SDK can quote what the server sent, so only the kind of a problem is told.
    match timeout(TIME_TO_START, serve_client((), transport)).await {
        Ok(Ok(client)) => Ok(client),
        Ok(Err(_)) => Err("`neocloud mcp` ended or did not speak MCP".to_owned()),
        Err(_) => Err("`neocloud mcp` did not answer in time".to_owned()),
    }
}

#[derive(Debug, PartialEq)]
enum Operation {
    /// Lists what the server offers.
    Tools,
    Call {
        tool: &'static str,
        arguments: Value,
        /// Whether it can be unknown afterwards what it did.
        is_change: bool,
    },
}

impl Operation {
    fn parse(arguments: impl Iterator<Item = Result<String, String>>) -> Result<Self, String> {
        // One more than any operation has, which is enough to see that there are too many.
        let arguments = arguments.take(4).collect::<Result<Vec<_>, _>>()?;
        let arguments = arguments.iter().map(String::as_str).collect::<Vec<_>>();
        let read = |tool, arguments| Self::Call {
            tool,
            arguments,
            is_change: false,
        };
        let change = |tool, arguments| Self::Call {
            tool,
            arguments,
            is_change: true,
        };
        Ok(match arguments[..] {
            ["tools"] => Self::Tools,
            ["platform_info"] => read("platform_info", json!({})),
            ["list_apps"] => read("list_apps", json!({})),
            ["get_app", name] => read("get_app", json!({ "name": bounded(name)? })),
            ["list_revisions", name] => read("list_revisions", json!({ "name": bounded(name)? })),
            ["get_revision", name, version] => read(
                "get_revision",
                json!({ "name": bounded(name)?, "version": number("VERSION", version)? }),
            ),
            ["read_logs", name] => read("read_logs", json!({ "name": bounded(name)? })),
            ["read_logs", name, limit] => read(
                "read_logs",
                json!({ "name": bounded(name)?, "limit": number("LIMIT", limit)? }),
            ),
            ["deploy_app", name, file] => change(
                "deploy_app",
                json!({ "name": bounded(name)?, "archive_base64": STANDARD.encode(archive(file)?) }),
            ),
            ["rollback_app", name, version] => change(
                "rollback_app",
                json!({ "name": bounded(name)?, "version": number("VERSION", version)? }),
            ),
            _ => return Err(format!("this is no operation\n{USAGE}")),
        })
    }

    async fn ask(self, client: &Client) -> Result<String, String> {
        match self {
            Self::Tools => {
                let tools = timeout(TIME_TO_ANSWER, client.list_all_tools())
                    .await
                    .map_err(|_| "the list of tools did not come in time".to_owned())?
                    .map_err(|error| problem(&error, false))?;
                let names = tools.iter().map(|tool| tool.name.as_ref());
                Ok(json!(names.collect::<Vec<&str>>()).to_string())
            }
            Self::Call {
                tool,
                arguments,
                is_change,
            } => call(client, tool, arguments, is_change).await,
        }
    }
}

async fn call(
    client: &Client,
    tool: &'static str,
    arguments: Value,
    is_change: bool,
) -> Result<String, String> {
    let arguments: JsonObject = match arguments {
        Value::Object(arguments) => arguments,
        _ => JsonObject::new(),
    };
    let request = CallToolRequestParams::new(tool).with_arguments(arguments);
    let result = timeout(TIME_TO_ANSWER, client.call_tool(request))
        .await
        .map_err(|_| unanswered("no answer came in time", is_change))?
        .map_err(|error| problem(&error, is_change))?;
    let text = match &result.content[..] {
        [content] => content.as_text().map(|content| content.text.as_str()),
        _ => None,
    };
    if result.is_error == Some(true) {
        // `neocloud mcp` writes this for people: the status of the API and why.
        let token = env::var(TOKEN_VARIABLE).unwrap_or_default();
        let text = text.map(|text| presentable(text, &token));
        return Err(text.unwrap_or_else(|| unanswered("the tool failed without a text", is_change)));
    }
    text.filter(|text| serde_json::from_str::<Value>(text).is_ok())
        .map(str::to_owned)
        .ok_or_else(|| unanswered("the answer is not one JSON text", is_change))
}

/// Without the text of the SDK or the server, which can quote what was sent.
fn problem(error: &ServiceError, is_change: bool) -> String {
    match error {
        ServiceError::McpError(error)
            if [ErrorCode::INVALID_PARAMS, ErrorCode::METHOD_NOT_FOUND].contains(&error.code) =>
        {
            format!(
                "the MCP server refused the request with code {}: it has no such tool, or the arguments do not fit",
                error.code.0
            )
        }
        ServiceError::McpError(error) => unanswered(
            &format!("the MCP server failed with code {}", error.code.0),
            is_change,
        ),
        _ => unanswered("the connection to the MCP server failed", is_change),
    }
}

/// A change that got no answer can still have been made, and a second one could undo what somebody else did since.
fn unanswered(problem: &str, is_change: bool) -> String {
    if is_change {
        format!(
            "{problem}. The change may have been made: do not repeat it, and look at list_revisions and then get_app"
        )
    } else {
        problem.to_owned()
    }
}

/// `text` for a terminal: not endless, without control characters, and without the token, in case that a server repeats it.
fn presentable(text: &str, token: &str) -> String {
    let text = if token.is_empty() {
        text.to_owned()
    } else {
        text.replace(token, "[redacted]")
    };
    let is_cut = text.chars().nth(LONGEST_REFUSAL).is_some();
    let shown = text.chars().take(LONGEST_REFUSAL);
    let shown = shown.map(|letter| match letter {
        '\n' => '\n',
        letter if letter.is_control() => ' ',
        letter => letter,
    });
    shown.chain(is_cut.then_some('…')).collect()
}

fn bounded(name: &str) -> Result<&str, String> {
    if name.len() > LONGEST_NAME {
        return Err("NAME is too long".to_owned());
    }
    Ok(name)
}

fn number(what: &str, text: &str) -> Result<u32, String> {
    text.parse()
        .map_err(|_| format!("{what} has to be a whole number"))
}

/// Refuses what cannot be a `.tar.gz`, so that a wrong path sends no other file to the server.
fn archive(path: &str) -> Result<Vec<u8>, String> {
    let unreadable = |error: io::Error| format!("cannot read FILE: {error}");
    // Before it is opened, because that waits for a writer if it is a pipe.
    if !fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err("FILE is no regular file".to_owned());
    }
    let mut content = Vec::new();
    // The file can grow in the meantime, so its size from before does not count.
    File::open(path)
        .and_then(|file| file.take(LARGEST_ARCHIVE + 1).read_to_end(&mut content))
        .map_err(unreadable)?;
    if content.len() as u64 > LARGEST_ARCHIVE {
        return Err("FILE has more than 8 MiB".to_owned());
    }
    if !content.starts_with(&[0x1f, 0x8b]) {
        return Err("FILE is no .tar.gz".to_owned());
    }
    Ok(content)
}

// `cargo test -p neocloud-mcp --example operator` runs these.
#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Operation, String> {
        Operation::parse(line.split_whitespace().map(|word| Ok(word.to_owned())))
    }

    #[test]
    fn numbers_are_numbers_for_the_tool() {
        let expected = Operation::Call {
            tool: "rollback_app",
            arguments: json!({ "name": "hello", "version": 3 }),
            is_change: true,
        };
        assert_eq!(parse("rollback_app hello 3"), Ok(expected));
    }

    #[test]
    fn a_wrong_line_is_not_repeated() {
        for line in [
            "",
            "secret",
            "tools secret",
            "get_app",
            "get_app hello secret",
            "get_revision hello secret",
            "read_logs hello -1",
            "rollback_app hello 1 secret",
        ] {
            let problem = parse(line).unwrap_err();
            assert!(!problem.contains("secret"), "{line}: {problem}");
        }
    }

    #[test]
    fn only_an_archive_is_sent() {
        let folder = env!("CARGO_MANIFEST_DIR");
        let problem = "FILE is no regular file".to_owned();
        assert_eq!(archive(folder), Err(problem));
        let problem = "FILE is no .tar.gz".to_owned();
        assert_eq!(archive(&format!("{folder}/Cargo.toml")), Err(problem));
    }

    #[test]
    fn a_refusal_is_shown_without_the_token_and_control_characters() {
        assert_eq!(
            presentable("HTTP 401\n\u{1b}[2Jtoken abc", "abc"),
            "HTTP 401\n [2Jtoken [redacted]"
        );
        assert_eq!(presentable("HTTP 404", ""), "HTTP 404");
        let long = presentable(&"é".repeat(LONGEST_REFUSAL + 1), "");
        assert_eq!(long.chars().count(), LONGEST_REFUSAL + 1);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn only_a_change_without_an_answer_warns_against_a_second_one() {
        let error = ServiceError::TransportClosed;
        assert!(problem(&error, true).contains("do not repeat"));
        assert!(!problem(&error, false).contains("do not repeat"));
    }
}
