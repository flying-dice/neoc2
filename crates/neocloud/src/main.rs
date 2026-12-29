//! NeoCloud's server, which runs apps and gives them the requests for their URLs.

mod api;
mod app;
mod apps;
mod body;
mod database;
mod deployments;
mod http;
mod postgres;
mod queue;
mod running;
mod sandbox;
mod serving;

use std::{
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
use tokio::net::TcpListener;

use crate::{
    app::{App, Version},
    apps::Apps,
    deployments::Deployments,
    postgres::Postgres,
};

/// So that Luau collects large values of Rust in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const USAGE: &str = "usage: neocloud dev [--listen ADDRESS] FOLDER
       neocloud serve [--listen ADDRESS]";
const DEFAULT_ADDRESS: &str = "127.0.0.1:8080";

/// For what [`Arguments::listen`] is without the flag.
const LISTEN_VARIABLE: &str = "NEOCLOUD_LISTEN";
// These have no flags, because others can see the arguments of a program.
/// The address of a PostgreSQL, with a login that can create others and databases.
const DATABASE_VARIABLE: &str = "NEOCLOUD_DATABASE_URL";
/// What every request to the API has to bring.
const TOKEN_VARIABLE: &str = "NEOCLOUD_API_TOKEN";

type Outcome<T> = Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let Err(error) = run();
    // If nobody can read it, the status still says that there was one.
    let _ = writeln!(io::stderr(), "{error}");
    ExitCode::FAILURE
}

/// Until something fails.
fn run() -> Outcome<Infallible> {
    let Arguments { listen, command } = Arguments::parse(env::args_os().skip(1))?;
    let address = listen
        .or_else(|| variable(LISTEN_VARIABLE))
        .unwrap_or_else(|| DEFAULT_ADDRESS.to_owned());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    match command {
        Command::Dev(folder) => runtime.block_on(dev(App::from_folder(&folder)?, &address)),
        Command::Serve => runtime.block_on(serve(&address)),
    }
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
    Serve,
}

impl Arguments {
    fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let command = arguments.next().ok_or(USAGE)?;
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
        let command = match (command.to_str(), folder) {
            (Some("dev"), Some(folder)) => Command::Dev(folder),
            (Some("serve"), None) => Command::Serve,
            _ => return Err(USAGE.to_owned()),
        };
        Ok(Self { listen, command })
    }
}

fn database() -> Result<Option<PgConnectOptions>, String> {
    let address = variable(DATABASE_VARIABLE).map(|address| address.parse());
    address
        .transpose()
        .map_err(|error| format!("{DATABASE_VARIABLE}: {error}"))
}

/// With no apps yet. `database` is for theirs.
async fn listen(
    address: &str,
    database: Option<PgConnectOptions>,
) -> Outcome<(TcpListener, Arc<Apps>)> {
    let listener = TcpListener::bind(address)
        .await
        .map_err(|error| format!("cannot listen on {address}: {error}"))?;
    let cores = thread::available_parallelism()?.get();
    let apps = Apps::new(
        cores,
        listener.local_addr()?.port(),
        database.map(AppDatabases::new),
    );
    Ok((listener, Arc::new(apps)))
}

async fn dev(app: App, address: &str) -> Outcome<Infallible> {
    let (listener, apps) = listen(address, database()?).await?;
    let name = app.name.clone();
    let running = apps.start(Arc::new(app)).await;
    let running = running.map_err(|problem| problem.to_string())?;
    apps.set(name.clone(), Version::FIRST, running);
    say_where(&name.to_string(), &listener, &http::path_of(&name))?;
    http::serve(listener, http::router(apps)).await
}

/// All apps that are deployed, and the API.
async fn serve(address: &str) -> Outcome<Infallible> {
    let not_set = |name| format!("{name} is not set");
    let database = database()?.ok_or_else(|| not_set(DATABASE_VARIABLE))?;
    let token = variable(TOKEN_VARIABLE).ok_or_else(|| not_set(TOKEN_VARIABLE))?;
    let failed = |error| format!("cannot use the database: {error}");
    let store = Postgres::new(database.clone()).await.map_err(failed)?;
    let (listener, apps) = listen(address, Some(database)).await?;
    let deployments = Arc::new(Deployments::new(apps.clone(), store));
    deployments.restore().await.map_err(failed)?;
    say_where("NeoCloud", &listener, "/")?;
    let router = api::router(deployments, token).fallback_service(http::router(apps));
    http::serve(listener, router).await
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
    fn anything_else_shows_the_usage() {
        for arguments in [
            "",
            "shop",
            "dev",
            "dev a b",
            "dev --port 1 a",
            "dev a --listen",
            "serve a",
        ] {
            assert_eq!(parse(arguments), Err(USAGE.to_owned()), "{arguments}");
        }
    }
}
