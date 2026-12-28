//! NeoCloud's server, which runs apps and gives them the requests for their URLs.

mod app;
mod body;
mod database;
mod http;
mod queue;
mod running;
mod sandbox;
mod serving;

use std::{
    collections::BTreeMap,
    convert::Infallible,
    env,
    error::Error,
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
    thread,
};

use app_databases::AppDatabases;
use luau_vm::CountingAllocator;
use sqlx::postgres::PgConnectOptions;
use sqlx_module::Pool;
use tokio::net::TcpListener;

use crate::{
    app::{App, Name},
    running::RunningApp,
};

/// So that Luau collects large values of Rust in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const USAGE: &str = "usage: neocloud dev [--listen ADDRESS] FOLDER";
/// For what [`Arguments::listen`] is without the flag.
const LISTEN_VARIABLE: &str = "NEOCLOUD_LISTEN";
/// The address of a PostgreSQL, with a login that can create others and databases.
const DATABASE_VARIABLE: &str = "NEOCLOUD_DATABASE_URL";
/// As in the NeoCloud before this one.
const LONGEST_STATEMENT: &str = "10s";
/// Of one query, since they are in the server's memory before the limit of a VM counts them.
const MOST_BYTES_OF_ROWS: usize = 16 << 20;
const DEFAULT_ADDRESS: &str = "127.0.0.1:8080";

type Outcome<T> = Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let Err(error) = run();
    // If nobody can read it, the status still says that there was one.
    let _ = writeln!(io::stderr(), "{error}");
    ExitCode::FAILURE
}

/// Until something fails.
fn run() -> Outcome<Infallible> {
    let arguments = Arguments::parse(env::args_os().skip(1))?;
    let app = App::from_folder(&arguments.folder)?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(serve(app, &arguments.listen))
}

#[derive(Debug, PartialEq)]
struct Arguments {
    /// Where the server listens, such as `127.0.0.1:8080`.
    listen: String,
    folder: PathBuf,
}

impl Arguments {
    fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        if arguments.next().is_none_or(|command| command != "dev") {
            return Err(USAGE.to_owned());
        }
        let mut listen = None;
        let mut folder = None;
        while let Some(argument) = arguments.next() {
            if argument == "--listen" {
                let address = arguments
                    .next()
                    .and_then(|address| address.into_string().ok());
                listen = Some(address.ok_or(USAGE)?);
            } else if folder.is_some() || argument.as_encoded_bytes().starts_with(b"-") {
                return Err(USAGE.to_owned());
            } else {
                folder = Some(PathBuf::from(argument));
            }
        }
        Ok(Self {
            listen: listen
                .or_else(|| variable(LISTEN_VARIABLE))
                .unwrap_or_else(|| DEFAULT_ADDRESS.to_owned()),
            folder: folder.ok_or(USAGE)?,
        })
    }
}

fn variable(name: &str) -> Option<String> {
    env::var(name).ok().filter(|text| !text.is_empty())
}

/// The app's own, if the server has a PostgreSQL for apps.
async fn open_database(app: &Name) -> Outcome<Option<Arc<Pool>>> {
    let Some(address) = variable(DATABASE_VARIABLE) else {
        return Ok(None);
    };
    let administrator: PgConnectOptions = address
        .parse()
        .map_err(|error| format!("{DATABASE_VARIABLE}: {error}"))?;
    let databases = AppDatabases::new(administrator);
    let database = databases.open(&app.to_string()).await;
    let database = database.map_err(|error| format!("{app}: {error}"))?;
    let database = database.options([("statement_timeout", LONGEST_STATEMENT)]);
    let pool =
        Pool::new(database, MOST_BYTES_OF_ROWS).map_err(|error| format!("{app}: {error}"))?;
    Ok(Some(Arc::new(pool)))
}

async fn serve(app: App, address: &str) -> Outcome<Infallible> {
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| format!("cannot listen on {address}: {error}"))?;
    let address = listener.local_addr()?;
    let cores = thread::available_parallelism()?.get();
    let app = Arc::new(app);
    let database = open_database(&app.name).await?;
    let running = RunningApp::start(app.clone(), cores, address.port(), database).await?;
    let name = app.name.clone();
    // Goes on if nobody can read it.
    let _ = writeln!(io::stdout(), "{name} is at http://{address}/apps/{name}/");
    let apps = Arc::new(BTreeMap::from([(name, running)]));
    http::serve(listener, apps).await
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
            listen: "[::1]:80".into(),
            folder: "shop".into(),
        };
        assert_eq!(parse("dev shop --listen [::1]:80"), Ok(expected));
    }

    #[test]
    fn anything_else_shows_the_usage() {
        for arguments in [
            "",
            "shop",
            "dev",
            "dev a b",
            "dev --port 1 a",
            "dev a --listen",
        ] {
            assert_eq!(parse(arguments), Err(USAGE.to_owned()), "{arguments}");
        }
    }
}
