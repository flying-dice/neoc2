//! What `@neocloud/sql` needs of a [`Pool`]: queries with JSON for the parameters and the rows, and several statements in one transaction.
//!
//! Only programs in Rust can call this. Scripts get nothing of it from [`queries`](crate::queries).

use futures_util::TryStreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{
    AssertSqlSafe, Connection, Executor, SqlSafeStr, Statement as _,
    postgres::{PgConnection, PgStatement},
};

use crate::{
    error::Error,
    json::{self, Budget},
    pools::{self, Pool},
};

/// Runs what [`execute_guarded`] has put into the setting. `EXECUTE` takes several statements, but none that ends the transaction.
const EXECUTE_SETTING: &str = "DO $$
DECLARE
    changed bigint;
BEGIN
    EXECUTE current_setting('neoc.statements');
    GET DIAGNOSTICS changed = ROW_COUNT;
    PERFORM set_config('neoc.changed', changed::text, true);
END $$";

/// One of a [`Pool::batch`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    /// Without `params` and `rows`, this can be several statements with `;` between them.
    pub sql: String,
    /// For `$1`, `$2` and so on.
    #[serde(default)]
    pub params: Vec<Value>,
    /// Whether the result has the rows, and not how many were changed.
    #[serde(default)]
    pub rows: bool,
}

/// These wait on the thread that calls them. That must not be one that runs tasks of tokio, where they panic.
///
/// The type that a parameter has in the SQL decides how its value goes there:
/// - `null` is `NULL`.
/// - For `json` and `jsonb`, a string is JSON already. Everything else becomes JSON.
/// - For a text, lists and objects become JSON.
/// - A string for any other type needs a cast in the SQL, such as `$1::date`.
///
/// In the rows, JSON is nested. Values of types that JSON does not have are as PostgreSQL's `to_jsonb` makes them, such as a string for a `timestamptz`.
impl Pool {
    /// Returns a list with an object for each row, which has the values by the names of their columns.
    ///
    /// If this fails, also because the rows are too large, the statement has written nothing.
    pub fn query(&self, sql: &str, params: &[Value]) -> Result<Value, Error> {
        self.in_transaction(async |connection, budget| fetch(connection, sql, params, budget).await)
    }

    /// Returns how many rows it changed. Without `params`, `sql` can be several statements with `;` between them. PostgreSQL runs these in one
    /// transaction, unless they say otherwise.
    pub fn exec(&self, sql: &str, params: &[Value]) -> Result<u64, Error> {
        pools::with_connection(self.key(), async |connection, _| {
            if params.is_empty() {
                let result = sqlx::raw_sql(AssertSqlSafe(sql)).execute(connection);
                return Ok(result.await?.rows_affected());
            }
            execute(connection, sql, params).await
        })
    }

    /// Runs all in one transaction, or none if one fails. Returns a list with an object for each, which has either `rows` or `rows_affected`.
    /// Where a [`Statement`] has several in its SQL, `rows_affected` is that of the last.
    ///
    /// All rows together count for the limit of the pool. A statement that would end the transaction, such as `COMMIT`, is an error.
    pub fn batch(&self, statements: &[Statement]) -> Result<Value, Error> {
        self.in_transaction(async |connection, budget| {
            let mut results = Vec::with_capacity(statements.len());
            for Statement { sql, params, rows } in statements {
                results.push(if *rows {
                    let rows = fetch(connection, sql, params, budget).await?;
                    json!({ "rows": rows })
                } else {
                    let changed = if params.is_empty() {
                        execute_guarded(connection, sql).await?
                    } else {
                        execute(connection, sql, params).await?
                    };
                    json!({ "rows_affected": changed })
                });
            }
            Ok(Value::Array(results))
        })
    }

    fn in_transaction(
        &self,
        run: impl AsyncFnOnce(&mut PgConnection, &mut Budget) -> Result<Value, Error>,
    ) -> Result<Value, Error> {
        let result = pools::with_connection(self.key(), async |connection, most_bytes| {
            let mut transaction = connection.begin().await?;
            let mut budget = Budget::new(most_bytes);
            let result = run(&mut *transaction, &mut budget).await;
            match &result {
                Ok(_) => transaction.commit().await?,
                // This closes, and PostgreSQL rolls back then.
                Err(error) if error.breaks_connection() => (),
                // The first error is the one to report. If this fails too, the pool does not use the connection again.
                Err(_) => drop(transaction.rollback().await),
            }
            result
        });
        result.map_err(Error::rolled_back)
    }
}

async fn prepare(connection: &mut PgConnection, sql: &str) -> Result<PgStatement, Error> {
    let statement = connection.prepare(AssertSqlSafe(sql).into_sql_str());
    Ok(statement.await?)
}

/// `params` must not be empty in a transaction, because this could end it otherwise. No statement that does so has parameters.
async fn execute(connection: &mut PgConnection, sql: &str, params: &[Value]) -> Result<u64, Error> {
    let arguments = json::arguments(&prepare(connection, sql).await?, params)?;
    let query = sqlx::query_with(AssertSqlSafe(sql), arguments);
    Ok(query.execute(connection).await?.rows_affected())
}

/// Any number of statements, inside of a transaction that they cannot end.
async fn execute_guarded(connection: &mut PgConnection, sql: &str) -> Result<u64, Error> {
    // `DO` takes no parameters. The setting lasts as long as the transaction.
    let set = sqlx::query("SELECT set_config('neoc.statements', $1, true)").bind(sql);
    set.execute(&mut *connection).await?;
    sqlx::raw_sql(EXECUTE_SETTING)
        .execute(&mut *connection)
        .await?;
    let changed = sqlx::query_scalar("SELECT current_setting('neoc.changed')::bigint");
    let changed: i64 = changed.fetch_one(connection).await?;
    Ok(changed.unsigned_abs())
}

async fn fetch(
    connection: &mut PgConnection,
    sql: &str,
    params: &[Value],
    budget: &mut Budget,
) -> Result<Value, Error> {
    let statement = prepare(connection, sql).await?;
    let arguments = json::arguments(&statement, params)?;
    // Such as `COMMIT`.
    if statement.columns().is_empty() && params.is_empty() {
        execute_guarded(connection, sql).await?;
        return Ok(json!([]));
    }
    let mut rows = Vec::new();
    let mut foreign = Vec::new();
    let mut problem = None;
    let mut stream = sqlx::query_with(AssertSqlSafe(sql), arguments).fetch(&mut *connection);
    // To the end in any case, so that the connection can be used again.
    while let Some(row) = stream.try_next().await? {
        if problem.is_none() {
            match json::object(&row, rows.len(), &mut foreign, budget) {
                Ok(object) => rows.push(object),
                Err(error) => problem = Some(error),
            }
        }
    }
    drop(stream);
    if let Some(problem) = problem {
        return Err(problem);
    }
    json::convert(connection, &foreign, &mut rows, budget).await?;
    Ok(rows.into_iter().map(Value::Object).collect())
}
