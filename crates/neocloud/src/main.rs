//! NeoCloud's server, which runs apps and gives them the requests for their URLs, and the commands for its operators.

mod access;
mod api;
mod app;
mod apps;
mod assets;
mod body;
mod console;
mod crypto;
mod database;
mod deployments;
mod feed;
mod github;
mod http;
mod init;
mod invoke;
mod json;
mod kv;
mod kv_store;
mod library;
mod logs;
mod manifest;
mod operator;
mod platform;
mod policy;
mod postgres;
mod query;
mod queue;
mod reload;
mod running;
mod sandbox;
mod services;
mod serving;
mod settings;
mod sql;
mod web_helpers;

use std::{
    convert::Infallible,
    env,
    error::Error,
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    thread,
};

use app_databases::AppDatabases;
use axum::Router;
use luau_vm::CountingAllocator;
use neoc_packages::new_files;
use sqlx::postgres::PgConnectOptions;
use tokio::net::TcpListener;

use crate::{
    app::{App, Version},
    apps::Apps,
    deployments::{Deployments, Store},
    kv_store::KvStore,
    policy::{SECRET_KEY_VARIABLE, SecretKey},
    postgres::Postgres,
    reload::Reload,
};

/// So that Luau collects large values of Rust in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const USAGE: &str = "\
usage: neocloud dev [--listen ADDRESS] FOLDER
       neocloud init [FOLDER]
       neocloud serve [--listen ADDRESS]
       neocloud mcp
       neocloud [--server URL] list
       neocloud [--server URL] status NAME
       neocloud [--server URL] deploy NAME FOLDER_OR_TGZ
       neocloud [--server URL] history NAME
       neocloud [--server URL] logs NAME [--limit N]
       neocloud [--server URL] access NAME
       neocloud [--server URL] setting NAME KEY
       neocloud [--server URL] secret NAME KEY
       neocloud [--server URL] unset NAME KEY
       neocloud [--server URL] rollback NAME VERSION
       neocloud [--server URL] remove NAME --yes
       neocloud [--server URL] source NAME [OWNER/REPO ASSET [--pin TAG] [--automatic] [--resume]]
       neocloud [--server URL] sync NAME [OWNER/REPO ASSET TAG FILE]
       neocloud [--server URL] promote NAME
       neocloud -h | --help | -V | --version";

const DEFAULT_ADDRESS: &str = "127.0.0.1:8080";

/// For what [`Arguments::listen`] is without the flag.
const LISTEN_VARIABLE: &str = "NEOCLOUD_LISTEN";
// These have no flags, because others can see the arguments of a program.
/// The address of a PostgreSQL, with a login that can create others and databases.
const DATABASE_VARIABLE: &str = "NEOCLOUD_DATABASE_URL";
/// What every request to the API has to bring.
const TOKEN_VARIABLE: &str = "NEOCLOUD_API_TOKEN";
/// The server that `mcp` and the commands for operators reach. For the latter, the flag `--server` wins.
const SERVER_VARIABLE: &str = "NEOCLOUD_URL";

/// What `--help` shows.
fn help() -> String {
    format!(
        "\
Runs apps on a server.

{USAGE}

commands:
  dev FOLDER     answers requests with the app in FOLDER, and loads it again when its files change
  init [FOLDER]  writes a first app into FOLDER, by default the current one. Changes no file that is there
  serve          answers with all apps that are deployed to it, and has the API to deploy them
  mcp            gives an assistant the API of a running server, as an MCP server on stdin and stdout

commands for operators of a server, each of which prints its answer as one line of JSON:
  list      shows all apps
  status    shows an app, and why its last change failed
  deploy    deploys a folder or a `.tar.gz`. Of a folder, it sends only the files of the app
  history   shows the versions of an app
  logs      shows what happened to an app, the newest first
  access    shows what an app may use, and the names of its settings and secrets
  setting   sets a setting to exactly what comes on stdin, as in: printf %s fast | neocloud setting shop MODE
  secret    the same for a secret
  unset     removes a setting or a secret
  rollback  goes back to a version
  remove    deletes an app with all its versions
  source    shows where the releases of an app come from, or sets all of it
  sync      fetches the release that the source names, or sends the one in FILE
  promote   makes a release live with the approval on stdin:
            {{\"repository\":\"OWNER/REPO\",\"asset\":\"ASSET\",\"tag\":\"TAG\",\"sha256\":\"SHA256\",\"grant\":[]}}

flags:
  --listen ADDRESS  where the server listens, by default {DEFAULT_ADDRESS}
  --server URL      the server of the operator: HTTPS, or HTTP on this computer
  -h, --help        shows this
  -V, --version     shows the version

environment:
  {LISTEN_VARIABLE}        the same as --listen, which wins
  {DATABASE_VARIABLE}  the address of a PostgreSQL. `serve` needs it, and with it apps have databases.
  {TOKEN_VARIABLE}     what every request to the API has to bring. `serve` and `mcp` need it. So do the commands for operators.
  {SERVER_VARIABLE}           the same as --server, which wins. `mcp` needs it, and has no flag for it
  {SECRET_KEY_VARIABLE}    64 hexadecimal digits that encrypt the secrets of apps. `serve` needs it only for secrets."
    )
}

type Outcome<T> = Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let Err(error) = run() else {
        return ExitCode::SUCCESS;
    };
    // If nobody can read it, the status still says that there was one.
    let _ = writeln!(io::stderr(), "{error}");
    ExitCode::FAILURE
}

/// A server runs until something fails.
fn run() -> Outcome<()> {
    let Arguments { listen, command } = Arguments::parse(env::args_os().skip(1))
        .map_err(|problem| format!("{problem}\n{USAGE}"))?;
    match command {
        Command::Help => tell(&help()),
        Command::Version => tell(concat!("neocloud ", env!("CARGO_PKG_VERSION"))),
        Command::Dev(folder) => {
            let app = App::from_folder(&folder)?;
            match runtime()?.block_on(dev(app, folder, &address(listen)))? {}
        }
        Command::Init(folder) => tell(&init(&folder, &address(None))?),
        Command::Serve => match runtime()?.block_on(serve(&address(listen)))? {},
        // Returns once the assistant closes stdin. Stdout is only for the protocol.
        Command::Mcp => neocloud_mcp::run()?,
        Command::Operate(call) => call.run(io::stdout())?,
    }
    Ok(())
}

/// Writes a first app, and returns what to do with it. `address` is where `neocloud dev` will listen.
fn init(folder: &Path, address: &str) -> Result<String, String> {
    let name = init::create(folder)?;
    let path = http::path_of(&name);
    let open = if has_port_zero(address) {
        format!("Then open the URL that it prints, which ends with {path}")
    } else {
        format!("Then open: http://{address}{path}")
    };
    Ok(format!(
        "created {} and {} for the app {name}\nStart it with: neocloud dev {}\n{open}",
        app::MAIN,
        manifest::FILE,
        new_files::as_argument(folder),
    ))
}

/// With it, the system chooses a free port only once the server listens. It can also be written as `00`.
fn has_port_zero(address: &str) -> bool {
    let port = address
        .rsplit_once(':')
        .map(|(_, port)| port.parse::<u16>());
    port == Some(Ok(0))
}

/// Goes on if nobody can read it.
fn tell(text: &str) {
    let _ = writeln!(io::stdout(), "{text}");
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
}

/// Where the server listens. `flag` is [`Arguments::listen`].
fn address(flag: Option<String>) -> String {
    flag.or_else(|| variable(LISTEN_VARIABLE))
        .unwrap_or_else(|| DEFAULT_ADDRESS.to_owned())
}

/// `None` if it is empty.
fn variable(name: &str) -> Option<String> {
    env::var(name).ok().filter(|text| !text.is_empty())
}

#[derive(Debug, PartialEq)]
struct Arguments {
    /// Where the server listens, such as `127.0.0.1:8080`.
    listen: Option<String>,
    command: Command,
}

#[derive(Debug, PartialEq)]
enum Command {
    /// With the folder of an app.
    Dev(PathBuf),
    /// With the folder for a new app.
    Init(PathBuf),
    Serve,
    /// Starts no server of its own, and needs no database.
    Mcp,
    /// Asks a server that runs already.
    Operate(operator::Call),
    Help,
    Version,
}

impl Command {
    /// The one that this argument asks for, if it is the flag for the help or the version.
    fn of_flag(argument: &OsStr) -> Option<Self> {
        match argument.to_str()? {
            "-h" | "--help" => Some(Self::Help),
            "-V" | "--version" => Some(Self::Version),
            _ => None,
        }
    }

    /// `arguments` are those behind `init`.
    fn parse_init(arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut folder = None;
        for argument in arguments {
            if let Some(command) = Self::of_flag(&argument) {
                return Ok(command);
            }
            if is_flag(&argument) {
                return Err(no_option(&argument));
            }
            // As from a variable that is not set. It would mean the current folder.
            if argument.is_empty() {
                return Err("FOLDER is empty".into());
            }
            if folder.replace(PathBuf::from(argument)).is_some() {
                return Err("`init` takes only one FOLDER".into());
            }
        }
        Ok(Self::Init(folder.unwrap_or_else(|| ".".into())))
    }

    /// `arguments` are those behind `mcp`. The problem does not repeat them, because one can be a token.
    fn parse_mcp(mut arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        match arguments.next() {
            None => Ok(Self::Mcp),
            Some(argument) => Self::of_flag(&argument).ok_or_else(|| {
                format!(
                    "`mcp` takes no arguments. Set {SERVER_VARIABLE} and {TOKEN_VARIABLE} instead"
                )
            }),
        }
    }
}

impl Arguments {
    fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let without_listen = |command| {
            Ok(Self {
                listen: None,
                command,
            })
        };
        let Some(name) = arguments.next() else {
            return Err("no command is named".into());
        };
        if let Some(command) = Command::of_flag(&name) {
            return without_listen(command);
        }
        if name == "init" {
            return without_listen(Command::parse_init(arguments)?);
        }
        if name == "mcp" {
            return without_listen(Command::parse_mcp(arguments)?);
        }
        if operator::is_command(&name) {
            return without_listen(operator::parse(name, arguments)?);
        }
        let takes_folder = match name.to_str() {
            Some("dev") => true,
            Some("serve") => false,
            _ if name == "--listen" || is_joined_listen(&name) => {
                return Err("--listen comes behind `dev` or `serve`".into());
            }
            _ if is_flag(&name) => {
                return Err(no_option(&name));
            }
            _ => return Err(format!("there is no command `{}`", name.to_string_lossy())),
        };
        let mut listen = None;
        let mut folder = None;
        while let Some(argument) = arguments.next() {
            if let Some(command) = Command::of_flag(&argument) {
                return without_listen(command);
            }
            if argument == "--listen" {
                let address = arguments.next().filter(|address| !is_flag(address));
                let address = address.and_then(|address| address.into_string().ok());
                listen = Some(address.ok_or("--listen needs an ADDRESS")?);
            } else if is_joined_listen(&argument) {
                return Err("write the address as `--listen ADDRESS`".into());
            } else if is_flag(&argument) {
                return Err(no_option(&argument));
            } else if takes_folder && folder.is_none() {
                folder = Some(PathBuf::from(argument));
            } else if takes_folder {
                return Err("`dev` takes only one FOLDER".into());
            } else {
                return Err("`serve` takes only options".into());
            }
        }
        let command = match folder {
            Some(folder) => Command::Dev(folder),
            None if takes_folder => return Err("`dev` needs a FOLDER".into()),
            None => Command::Serve,
        };
        Ok(Self { listen, command })
    }
}

/// Shows `…` for what is behind a `=`. It can be a password, and logs keep what is on stderr.
fn no_option(argument: &OsStr) -> String {
    let argument = argument.to_string_lossy();
    match argument.split_once('=') {
        Some((name, _)) => format!("there is no option `{name}=…`"),
        None => format!("there is no option `{argument}`"),
    }
}

/// As in `--listen=ADDRESS`, which is not the way to write it.
fn is_joined_listen(argument: &OsStr) -> bool {
    argument.to_string_lossy().starts_with("--listen=")
}

fn is_flag(argument: &OsStr) -> bool {
    argument.as_encoded_bytes().starts_with(b"-")
}

fn database() -> Result<Option<PgConnectOptions>, String> {
    let address = variable(DATABASE_VARIABLE).map(|address| address.parse());
    address
        .transpose()
        .map_err(|error| format!("{DATABASE_VARIABLE}: {error}"))
}

/// With no apps yet. `database` is for theirs, and `kv` has the keys and values of all of them.
async fn listen(
    address: &str,
    database: Option<PgConnectOptions>,
    kv: KvStore,
) -> Outcome<(TcpListener, Arc<Apps>)> {
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| format!("cannot listen on {address}: {error}"))?;
    let cores = thread::available_parallelism()?.get();
    let apps = Apps::new(
        cores,
        listener.local_addr()?.port(),
        database.map(AppDatabases::new),
        kv,
    );
    Ok((listener, Arc::new(apps)))
}

/// `app` is from `folder`.
async fn dev(app: App, folder: PathBuf, address: &str) -> Outcome<Infallible> {
    let (listener, apps) = listen(address, database()?, KvStore::in_memory()).await?;
    let app = Arc::new(app);
    let name = app.name.clone();
    let running = apps.start(app.clone()).await;
    let running = running.map_err(|problem| problem.to_string())?;
    apps.activate(name.clone(), Version::FIRST, running).await;
    say_where(&name.to_string(), &listener, &http::path_of(&name))?;
    tokio::spawn(Reload::new(apps.clone(), app, folder).keep_up());
    http::serve(listener, http::router(apps)).await
}

/// All apps that are deployed, and the API.
async fn serve(address: &str) -> Outcome<Infallible> {
    let not_set = |name| format!("{name} is not set");
    let database = database()?.ok_or_else(|| not_set(DATABASE_VARIABLE))?;
    let token = variable(TOKEN_VARIABLE).ok_or_else(|| not_set(TOKEN_VARIABLE))?;
    let key = variable(SECRET_KEY_VARIABLE).map(|key| SecretKey::parse(&key, &token));
    let key = key.transpose()?;
    let failed = |error| format!("cannot use the database: {error}");
    let store = Postgres::new(database.clone()).await.map_err(failed)?;
    // After the store, which makes the schema for both.
    let kv = KvStore::postgres(database.clone()).await;
    let kv = kv.map_err(|error| failed(error.into()))?;
    let (listener, apps) = listen(address, Some(database), kv).await?;
    let deployments = Arc::new(Deployments::new(apps.clone(), store, key));
    deployments.restore().await.map_err(failed)?;
    say_where("NeoCloud", &listener, "/")?;
    http::serve(listener, router(deployments, token, apps)?).await
}

/// The API, the console, and the apps for everything else.
fn router<S: Store>(
    deployments: Arc<Deployments<S>>,
    token: String,
    apps: Arc<Apps>,
) -> io::Result<Router> {
    // The check of the token is only on the routes of the API, so everyone can load the console.
    let router = api::router(deployments, token).merge(console::router()?);
    Ok(router.fallback_service(http::router(apps)))
}

fn say_where(what: &str, listener: &TcpListener, path: &str) -> io::Result<()> {
    let address = listener.local_addr()?;
    // Goes on if nobody can read it.
    let _ = writeln!(io::stdout(), "{what} is at http://{address}{path}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &str) -> Result<Arguments, String> {
        Arguments::parse(arguments.split_whitespace().map(OsString::from))
    }

    #[test]
    fn a_folder_and_an_address_are_enough() {
        let expected = Arguments {
            listen: Some("[::1]:80".into()),
            command: Command::Dev("shop".into()),
        };
        assert_eq!(parse("dev shop --listen [::1]:80"), Ok(expected));
    }

    #[test]
    fn help_and_version_need_nothing_else() {
        for (line, command) in [
            ("-h", Command::Help),
            ("--version", Command::Version),
            ("dev --help", Command::Help),
            ("serve --listen a -V", Command::Version),
            ("init shop --help", Command::Help),
            ("init -V", Command::Version),
            ("mcp --help", Command::Help),
            ("mcp -V", Command::Version),
        ] {
            let parsed = parse(line).map(|parsed| parsed.command);
            assert_eq!(parsed, Ok(command), "{line}");
        }
    }

    #[test]
    fn commands_for_operators_are_told_from_the_others() {
        for line in ["list", "--server https://example.com status shop"] {
            let parsed = parse(line).map(|parsed| parsed.command);
            assert!(matches!(parsed, Ok(Command::Operate(_))), "{line}");
        }
        let help = parse("deploy --help").map(|parsed| parsed.command);
        assert_eq!(help, Ok(Command::Help));
        let problem = "--server comes before a command for a server, such as `list`";
        assert_eq!(parse("--server a dev shop"), Err(problem.to_owned()));
    }

    #[test]
    fn a_new_app_comes_into_the_current_folder_or_another_one() {
        for (line, folder) in [("init", "."), ("init shop", "shop")] {
            let parsed = parse(line).map(|parsed| parsed.command);
            assert_eq!(parsed, Ok(Command::Init(folder.into())), "{line}");
        }
        let empty = Arguments::parse(["init", ""].into_iter().map(OsString::from));
        assert_eq!(empty, Err("FOLDER is empty".to_owned()));
    }

    #[test]
    fn a_new_app_names_its_url_only_if_the_port_is_known() {
        let parent = tempfile::tempdir().unwrap();
        let cases = [
            (DEFAULT_ADDRESS, "Then open: http://127.0.0.1:8080/apps/"),
            ("[::1]:80", "Then open: http://[::1]:80/apps/"),
            ("localhost:08080", "Then open: http://localhost:08080/apps/"),
            ("127.0.0.1:0", "Then open the URL that it prints"),
            ("127.0.0.1:0000", "Then open the URL that it prints"),
            ("[::1]:00", "Then open the URL that it prints"),
            ("localhost:0", "Then open the URL that it prints"),
        ];
        for (index, (address, start)) in cases.into_iter().enumerate() {
            let folder = parent.path().join(format!("shop{index}"));
            let text = init(&folder, address).unwrap();
            let last = text.lines().last().unwrap();
            assert!(last.starts_with(start), "{address}: {last}");
            assert!(last.ends_with(&format!("/apps/shop{index}/")), "{last}");
        }
    }

    #[test]
    fn an_assistant_needs_only_the_command() {
        let expected = Arguments {
            listen: None,
            command: Command::Mcp,
        };
        assert_eq!(parse("mcp"), Ok(expected));
    }

    #[test]
    fn a_token_behind_mcp_is_not_repeated() {
        let problem = "`mcp` takes no arguments. Set NEOCLOUD_URL and NEOCLOUD_API_TOKEN instead";
        for line in [
            "mcp secret",
            "mcp -secret",
            "mcp --api-token secret",
            "mcp --api-token=secret",
            "mcp --listen a",
        ] {
            assert_eq!(parse(line), Err(problem.to_owned()), "{line}");
        }
    }

    #[test]
    fn the_help_names_what_an_assistant_needs() {
        let help = help();
        for text in ["       neocloud mcp\n", "  mcp  ", "  NEOCLOUD_URL  "] {
            assert!(help.contains(text), "{text}: {help}");
        }
    }

    #[test]
    fn anything_else_says_what_is_wrong() {
        for (line, problem) in [
            ("", "no command is named"),
            ("shop", "there is no command `shop`"),
            ("--port 1", "there is no option `--port`"),
            ("--listen a", "--listen comes behind `dev` or `serve`"),
            ("--listen=a", "--listen comes behind `dev` or `serve`"),
            ("dev", "`dev` needs a FOLDER"),
            ("dev a b", "`dev` takes only one FOLDER"),
            ("dev --port 1 a", "there is no option `--port`"),
            ("dev a --listen", "--listen needs an ADDRESS"),
            (
                "dev a --listen=[::1]:80",
                "write the address as `--listen ADDRESS`",
            ),
            ("dev a --listen --port", "--listen needs an ADDRESS"),
            ("init a b", "`init` takes only one FOLDER"),
            ("init --listen a", "there is no option `--listen`"),
            ("serve a", "`serve` takes only options"),
            ("--api-token=secret", "there is no option `--api-token=…`"),
            (
                "serve --api-token=secret",
                "there is no option `--api-token=…`",
            ),
        ] {
            assert_eq!(parse(line), Err(problem.to_owned()), "{line}");
        }
    }
}
