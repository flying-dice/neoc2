//! What `luau/platform/sql.luau` calls for `@neocloud/sql`: statements in the app's own database, with JSON for the parameters and the rows.
//!
//! [`Pool`] waits on the thread that calls it, so each statement runs on another one while its VM goes on. An app has as many at once as its pool has
//! connections. More wait in their VM, whose limit counts what they hold. If the request that waits is stopped, a statement that has not begun never
//! does. One that runs goes on until PostgreSQL is done or stops it, and keeps its turn until then.

use std::{
    fmt::{self, Display, Formatter},
    sync::Arc,
};

use luau_vm::{ErrorCode, Module, Offer, TextError};
use serde_json::Value;
use sqlx_module::{Pool, Statement};
use tokio::{
    runtime::Handle,
    sync::OwnedSemaphorePermit,
    task::{JoinError, JoinSet},
};

use crate::{
    database::{self, Database},
    json::{self, Found},
    library::module,
};

pub const MODULE: Module = module(c"@neocloud-host/sql", || {
    vec![
        Offer::new(c"is_nearly_full", json::is_nearly_full),
        Offer::new_async(c"query", query),
        Offer::new_async(c"exec", exec),
        Offer::new_async(c"batch", batch),
    ]
});

/// Each can take as long as PostgreSQL lets one, also when nobody waits for the batch any more.
const MOST_STATEMENTS: usize = 100;

/// `params` is a list as `json.luau` flattens it. So are the `statements` of [`batch`].
async fn query(sql: &str, params: Vec<&[u8]>) -> Result<Found, SqlError> {
    let turn = Turn::wait().await?;
    // Only now, so that what waits has no copies outside of the VM.
    let (params, _room) = list(&params)?;
    let sql = sql.to_owned();
    let rows = turn.run(move |pool| pool.query(&sql, &params)).await?;
    found(rows)
}

/// Returns how many rows it changed.
async fn exec(sql: &str, params: Vec<&[u8]>) -> Result<f64, SqlError> {
    let turn = Turn::wait().await?;
    let (params, _room) = list(&params)?;
    let sql = sql.to_owned();
    let changed = turn.run(move |pool| pool.exec(&sql, &params)).await?;
    Ok(changed as f64)
}

async fn batch(statements: Vec<&[u8]>) -> Result<Found, SqlError> {
    let turn = Turn::wait().await?;
    let (statements, _room) = list(&statements)?;
    let statements = read_statements(statements)?;
    let results = turn.run(move |pool| pool.batch(&statements)).await?;
    found(results)
}

/// Keep the room for as long as the values.
fn list(tokens: &[&[u8]]) -> Result<(Vec<Value>, json::Room), SqlError> {
    let (value, room) =
        json::document(tokens).map_err(|TextError(problem)| SqlError::argument(problem))?;
    match value {
        Value::Array(values) => Ok((values, room)),
        _ => Err(SqlError::argument("a list expected")),
    }
}

fn read_statements(statements: Vec<Value>) -> Result<Vec<Statement>, SqlError> {
    if statements.len() > MOST_STATEMENTS {
        let problem = format!("a batch takes {MOST_STATEMENTS} statements at most");
        return Err(SqlError::argument(problem));
    }
    serde_json::from_value(statements.into()).map_err(SqlError::argument)
}

/// For the script. From now on, its limit for JSON counts this.
fn found(result: Value) -> Result<Found, SqlError> {
    Found::from_document(result).map_err(|TextError(problem)| SqlError {
        code: "error".to_owned(),
        message: format!("{problem}. What was written stays"),
    })
}

/// To run one statement or batch.
struct Turn {
    pool: Arc<Pool>,
    server: Handle,
    permit: OwnedSemaphorePermit,
}

impl Turn {
    async fn wait() -> Result<Self, SqlError> {
        let database = database::current().map_err(|error| SqlError::of(&error))?;
        let Database {
            pool,
            turns,
            server,
        } = database;
        let permit = turns.acquire_owned().await.expect("nothing closes it");
        Ok(Self {
            pool,
            server,
            permit,
        })
    }

    async fn run<T: Send + 'static>(
        self,
        statement: impl FnOnce(&Pool) -> Result<T, sqlx_module::Error> + Send + 'static,
    ) -> Result<T, SqlError> {
        let Self {
            pool,
            server,
            permit,
        } = self;
        // If this is dropped, a statement that has not begun never does.
        let mut tasks = JoinSet::new();
        tasks.spawn_blocking_on(move || (statement(&pool), permit), &server);
        let done = tasks.join_next().await.expect("there is one");
        // The permit comes with the result, so that no more results than there are turns wait for their VMs.
        let (result, _permit) = done.map_err(|error| SqlError::not_ended(&error))?;
        result.map_err(|error| SqlError::of(&error))
    }
}

struct SqlError {
    code: String,
    message: String,
}

impl SqlError {
    fn of(error: &impl ErrorCode) -> Self {
        Self {
            code: error.code().to_owned(),
            message: error.to_string(),
        }
    }

    fn argument(problem: impl Display) -> Self {
        Self {
            code: "encode".to_owned(),
            message: problem.to_string(),
        }
    }

    fn not_ended(error: &JoinError) -> Self {
        Self {
            code: "io".to_owned(),
            message: format!("the statement did not run to its end: {error}"),
        }
    }
}

impl Display for SqlError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl ErrorCode for SqlError {
    fn code(&self) -> &str {
        &self.code
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use serde_json::json;
    use sqlx::postgres::PgConnectOptions;
    use tokio::{sync::oneshot, time::timeout};

    use super::*;

    #[test]
    fn a_batch_takes_statements_and_nothing_else() {
        let statements = vec![
            json!({ "sql": "SELECT 1" }),
            json!({ "sql": "SELECT $1", "params": [{ "a": [] }], "rows": true }),
        ];
        let read = read_statements(statements).ok().unwrap();
        assert!(read[0].params.is_empty() && !read[0].rows);
        assert!(read[1].params == [json!({ "a": [] })] && read[1].rows);
        for wrong in [
            json!("SELECT 1"),
            json!({ "params": [] }),
            json!({ "sql": "SELECT 1", "parameters": [] }),
        ] {
            assert!(read_statements(vec![wrong.clone()]).is_err(), "{wrong}");
        }
        let many = vec![json!({ "sql": "SELECT 1" }); MOST_STATEMENTS + 1];
        assert!(read_statements(many).is_err());
    }

    #[tokio::test]
    async fn without_a_database_each_call_is_an_error() {
        let no_params: Vec<&[u8]> = vec![b"[", b"]"];
        let error = query("SELECT 1", no_params).await.err().unwrap();
        assert!(
            error.message.contains("has no database for apps"),
            "{error}"
        );
    }

    /// Whatever VM they are of. One whose caller has gone counts until it ends.
    #[tokio::test]
    async fn an_app_has_no_more_statements_at_once_than_connections() {
        // It never connects.
        let pool = Pool::new(PgConnectOptions::new_without_pgpass(), 1 << 20);
        let database = Database::new(pool.ok().unwrap());
        let of_vm =
            || database::connect(Some(database.clone()), || database::current().ok().unwrap());
        let Database {
            pool,
            turns,
            server,
        } = of_vm();
        assert!(Arc::ptr_eq(&turns, &of_vm().turns));
        let connections = Pool::CONNECTIONS as usize;
        assert_eq!(turns.available_permits(), connections);

        let permit = turns.clone().acquire_owned().await.unwrap();
        let turn = Turn {
            pool,
            server,
            permit,
        };
        let (begin, begun) = oneshot::channel();
        let (end, ended) = mpsc::channel::<()>();
        let mut call = Box::pin(turn.run(move |_| {
            let _ = begin.send(());
            // Until `end` is dropped.
            let _ = ended.recv();
            Ok(())
        }));
        tokio::select! {
            _ = &mut call => panic!("it has not ended yet"),
            begun = begun => begun.unwrap(),
        }
        drop(call);
        assert_eq!(turns.available_permits(), connections - 1);
        drop(end);
        let all = timeout(
            Duration::from_secs(10),
            turns.acquire_many(Pool::CONNECTIONS),
        );
        assert!(all.await.is_ok());
    }
}
