//! Gives each app of NeoCloud a PostgreSQL database and a login of its own, which no other app can use.
//!
//! What an app sends is any SQL it likes, so PostgreSQL itself keeps the apps apart: a login owns its database and nothing else, and no other app's
//! login may connect to that. [Why it is not only a schema](../../../decisions/2026-12-28-give-each-app-a-database.md).

use std::{
    collections::HashMap,
    error::Error as StdError,
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use postgres_protocol::password::scram_sha_256;
use sqlx::{
    AssertSqlSafe, ConnectOptions, Connection, Executor, PgConnection, postgres::PgConnectOptions,
};
use tokio::sync::OnceCell;

/// In front of the app's name, for both its login and its database.
const PREFIX: &str = "neocloud_app_";
/// PostgreSQL cuts off what is longer, which could make one database of two.
const LONGEST_IDENTIFIER: usize = 63;
const LONGEST_NAME: usize = LONGEST_IDENTIFIER - PREFIX.len();
/// For one app, so that it leaves some to the others: PostgreSQL has 100 for all, unless its settings say otherwise. Enough for two versions of an app
/// with 10 each, and for connections that the server has given up but PostgreSQL has not.
const MOST_CONNECTIONS: u32 = 30;

/// The databases of all apps on one PostgreSQL server.
///
/// Only one of these may be in use for a server at a time, because each gives the logins new passwords.
pub struct AppDatabases {
    administrator: PgConnectOptions,
    /// Of the apps that were opened, by name. Each is empty until its app is ready, so that an app never gets two passwords, and none waits for another.
    opened: Mutex<HashMap<String, Arc<OnceCell<PgConnectOptions>>>>,
}

impl AppDatabases {
    /// The administrator must be allowed to create logins and databases (`CREATEROLE` and `CREATEDB`), but need not be a superuser.
    pub fn new(administrator: PgConnectOptions) -> Self {
        Self {
            administrator,
            opened: Mutex::default(),
        }
    }

    /// How to connect as this app, to its own database. Makes both the login and the database if they are not there.
    ///
    /// An app's data stays when this is called again, also by another process. Names that differ only in upper and lower case are different apps.
    ///
    /// Keep the result from scripts: it has the password. Whoever has that can also connect to other databases of the server that let every login in,
    /// as PostgreSQL's own `postgres` does.
    ///
    /// Limits: this waits for as long as PostgreSQL takes. And an app may change its own password in SQL. It then cannot make new connections until
    /// there is a new `AppDatabases`.
    pub async fn open(&self, app: &str) -> Result<PgConnectOptions, Error> {
        check_name(app)?;
        let options = self.opened().entry(app.to_owned()).or_default().clone();
        let identifier = format!("{PREFIX}{app}");
        let options = options.get_or_try_init(|| self.prepare(&identifier));
        options.await.cloned()
    }

    fn opened(&self) -> MutexGuard<'_, HashMap<String, Arc<OnceCell<PgConnectOptions>>>> {
        // Nothing panics while it is locked.
        self.opened.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `identifier` must need no escapes in SQL.
    async fn prepare(&self, identifier: &str) -> Result<PgConnectOptions, Error> {
        let password = new_password()?;
        let mut connection = self.administrator.connect().await?;
        prepare_login(&mut connection, identifier, &password).await?;
        prepare_database(&mut connection, identifier).await?;
        connection.close().await?;

        let administrator = self.administrator.clone();
        Ok(administrator
            .username(identifier)
            .password(&password)
            .database(identifier))
    }
}

// Each step below can be repeated, so what one call leaves undone, the next one does.

async fn prepare_login(
    connection: &mut PgConnection,
    identifier: &str,
    password: &str,
) -> Result<(), Error> {
    let has_login = exists(
        connection,
        "SELECT FROM pg_roles WHERE rolname = $1",
        identifier,
    );
    // A new login has no rights by default. To name those that it does not get would take a superuser.
    let verb = if has_login.await? { "ALTER" } else { "CREATE" };
    // What PostgreSQL stores of a password. Its log can show the statement, and nobody can connect with this.
    let verifier = scram_sha_256(password.as_bytes());
    run(
        connection,
        format!(
            r#"{verb} ROLE "{identifier}" LOGIN CONNECTION LIMIT {MOST_CONNECTIONS} PASSWORD '{verifier}'"#
        ),
    )
    .await?;
    // Only who can act as a role can give it a database.
    run(
        connection,
        format!(r#"GRANT "{identifier}" TO CURRENT_USER"#),
    )
    .await
}

async fn prepare_database(connection: &mut PgConnection, identifier: &str) -> Result<(), Error> {
    let has_database = exists(
        connection,
        "SELECT FROM pg_database WHERE datname = $1",
        identifier,
    );
    if !has_database.await? {
        // Every login may connect to a new database, so it lets nobody in yet. `template0` is always as PostgreSQL made it, and nobody is
        // connected to it, which would make this fail.
        let create = format!(
            r#"CREATE DATABASE "{identifier}" OWNER "{identifier}" TEMPLATE template0 ALLOW_CONNECTIONS false"#
        );
        run(connection, create).await?;
    }
    // Only the owner can do the rest, and an administrator with `NOINHERIT` does not have its rights.
    run(connection, format!(r#"SET ROLE "{identifier}""#)).await?;
    run(
        connection,
        format!(r#"REVOKE ALL ON DATABASE "{identifier}" FROM PUBLIC"#),
    )
    .await?;
    // PostgreSQL only warns if it takes nothing away.
    let is_public = "SELECT WHERE has_database_privilege('public', $1, 'CONNECT')";
    if exists(connection, is_public, identifier).await? {
        return Err(Error::Public(identifier.to_owned()));
    }
    run(
        connection,
        format!(r#"ALTER DATABASE "{identifier}" ALLOW_CONNECTIONS true"#),
    )
    .await
}

async fn exists(
    connection: &mut PgConnection,
    query: &'static str,
    identifier: &str,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query(query)
        .bind(identifier)
        .fetch_optional(connection);
    Ok(row.await?.is_some())
}

async fn run(connection: &mut PgConnection, statement: String) -> Result<(), Error> {
    connection.execute(AssertSqlSafe(statement)).await?;
    Ok(())
}

fn check_name(app: &str) -> Result<(), Error> {
    let is_allowed = |letter: u8| letter.is_ascii_alphanumeric() || b"-_".contains(&letter);
    if app.is_empty() || app.len() > LONGEST_NAME || !app.bytes().all(is_allowed) {
        return Err(Error::Name(app.to_owned()));
    }
    Ok(())
}

fn new_password() -> Result<String, Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(Error::Random)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[derive(Debug)]
pub enum Error {
    /// No app can have this name.
    Name(String),
    Database(sqlx::Error),
    /// Every login can still connect to the database with this name, so the app does not get it.
    Public(String),
    /// The system has no random bytes for a password.
    Random(getrandom::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name) => write!(
                formatter,
                "an app cannot have a database with the name `{}`: it takes 1 to {LONGEST_NAME} English letters, digits, `-` and `_`",
                name.escape_debug()
            ),
            Self::Database(error) => {
                write!(formatter, "cannot prepare the app's database: {error}")
            }
            Self::Public(database) => write!(
                formatter,
                "other logins can still connect to the database `{database}`"
            ),
            Self::Random(error) => write!(
                formatter,
                "cannot make a password for the app's database: {error}"
            ),
        }
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Name(_) | Self::Public(_) => None,
            Self::Database(error) => Some(error),
            Self::Random(error) => Some(error),
        }
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}
