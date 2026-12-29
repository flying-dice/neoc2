//! Keeps deployed apps in PostgreSQL.

use std::{collections::BTreeMap, error::Error, time::Duration};

use sqlx::{Connection, PgConnection, postgres::PgConnectOptions};
use tokio::time::timeout;

use crate::{
    app::{App, AppFiles, Name},
    deployments::{NotStored, Store},
};

type Outcome<T> = Result<T, Box<dyn Error + Send + Sync>>;

/// For each step of a change, whatever holds it up: a lock in the database, or a connection on which nothing comes any more.
const LONGEST_STEP: Duration = Duration::from_secs(10);

/// The lock in PostgreSQL that each change holds until its end. Any number does that nothing else in the database uses.
const CHANGES: i64 = 0x6e65_6f63_6c6f_7564;

/// Each use makes a connection of its own. There are few, and none is left that something has gone wrong with.
pub struct Postgres(PgConnectOptions);

impl Postgres {
    /// Makes its table if that is not there.
    pub async fn new(database: PgConnectOptions) -> Outcome<Self> {
        // PostgreSQL then gives up too, and does not go on with something that nobody waits for.
        let limit = LONGEST_STEP.as_millis().to_string();
        let postgres = Self(database.options([
            ("statement_timeout", limit.clone()),
            // Of a connection that was lost. It would hold the lock of all changes.
            ("idle_in_transaction_session_timeout", limit),
        ]));
        // A schema of its own, because the database can have tables of others.
        let tables = "
            CREATE SCHEMA IF NOT EXISTS neocloud;
            CREATE TABLE IF NOT EXISTS neocloud.app_files (
                app text NOT NULL,
                path text NOT NULL,
                content bytea NOT NULL,
                PRIMARY KEY (app, path)
            )";
        let mut connection = postgres.connect().await?;
        in_time(sqlx::raw_sql(tables).execute(&mut connection)).await?;
        Ok(postgres)
    }

    async fn connect(&self) -> Outcome<PgConnection> {
        in_time(PgConnection::connect_with(&self.0)).await
    }

    /// `None` leaves it without files, and so removes it.
    async fn replace(&self, name: &Name, files: Option<&AppFiles>) -> Result<(), NotStored> {
        let name = name.to_string();
        let mut connection = self.connect().await.map_err(NotStored::Failed)?;
        let change = async {
            let mut transaction = connection.begin().await?;
            // A change that did not answer in time can still go on in PostgreSQL. This waits for its end, so that the next statement sees what it did.
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(CHANGES)
                .execute(&mut *transaction)
                .await?;
            sqlx::query("DELETE FROM neocloud.app_files WHERE app = $1")
                .bind(&name)
                .execute(&mut *transaction)
                .await?;
            if let Some(files) = files {
                let (paths, contents): (Vec<_>, Vec<_>) = files.iter().unzip();
                let insert = "INSERT INTO neocloud.app_files SELECT $1, * FROM unnest($2::text[], $3::bytea[])";
                sqlx::query(insert)
                    .bind(&name)
                    .bind(paths)
                    .bind(contents)
                    .execute(&mut *transaction)
                    .await?;
            }
            Ok(transaction)
        };
        // PostgreSQL undoes what has no `COMMIT`.
        let transaction = in_time(change).await.map_err(NotStored::Failed)?;
        in_time(transaction.commit())
            .await
            .map_err(NotStored::Unsure)
    }
}

async fn in_time<T>(step: impl Future<Output = sqlx::Result<T>>) -> Outcome<T> {
    let done = timeout(LONGEST_STEP, step).await;
    Ok(done.map_err(|_| "PostgreSQL does not answer")??)
}

impl Store for Postgres {
    async fn save(&self, app: &App) -> Result<(), NotStored> {
        self.replace(&app.name, Some(&app.files)).await
    }

    async fn names(&self) -> Outcome<Vec<Name>> {
        let mut connection = self.connect().await?;
        let names = sqlx::query_scalar("SELECT DISTINCT app FROM neocloud.app_files ORDER BY app");
        let names: Vec<String> = in_time(names.fetch_all(&mut connection)).await?;
        let names = names.iter().map(|name| Ok(Name::new(name)?));
        names.collect()
    }

    async fn load(&self, name: &Name) -> Outcome<Option<App>> {
        let mut connection = self.connect().await?;
        let files = sqlx::query_as("SELECT path, content FROM neocloud.app_files WHERE app = $1")
            .bind(name.to_string());
        let files: Vec<(String, Vec<u8>)> = in_time(files.fetch_all(&mut connection)).await?;
        // An app that is kept has `main.luau` at least.
        Ok((!files.is_empty()).then(|| App {
            name: name.clone(),
            files: AppFiles::from(BTreeMap::from_iter(files)),
        }))
    }

    async fn remove(&self, name: &Name) -> Result<(), NotStored> {
        self.replace(name, None).await
    }
}
