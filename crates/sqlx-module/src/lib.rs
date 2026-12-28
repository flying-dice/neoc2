//! The native module behind `luau/init.luau`, which gives scripts a part of the crate `sqlx` with its own names.
//!
//! What scripts cannot hold yet, such as a pool of connections, stays here and has a key. `init.luau` keeps the keys to itself.

mod error;
mod pools;
mod values;

use neoc_module::{Data, Module};
use sqlx::{
    AssertSqlSafe, Column, Connection, Executor, Postgres, Row, SqlSafeStr,
    postgres::{PgArguments, PgConnection, PgRow},
    query::Query,
};

pub use error::Error;
pub use pools::Pool;

/// The files of Luau by their names, for a program that has this module built in.
pub const FILES: [(&str, &str); 2] = [
    ("init.luau", include_str!("../luau/init.luau")),
    ("native.luau", include_str!("../luau/native.luau")),
];

neoc_module::export!(|| {
    queries()
        .function_on_thread("connect", pools::connect)
        .function("connect_lazy", pools::connect_lazy)
});

/// All but `connect` and `connect_lazy`, so scripts reach no database with these alone. A program that has this module built in adds
/// functions with these names, which return [`Pool::key`].
pub fn queries() -> Module {
    Module::new()
        .function_on_thread("execute", execute)
        .function_on_thread("execute_raw", execute_raw)
        .function_on_thread("fetch", fetch)
}

/// Returns how many rows it changed. `parameters` is a list with a table for each, which has a `value` unless that is `nil`.
fn execute(pool: &str, sql: &str, parameters: Data) -> Result<f64, Error> {
    pools::with_connection(pool, async |connection| {
        let query = query(connection, sql, &parameters).await?;
        let result = query.execute(connection).await?;
        Ok(result.rows_affected() as f64)
    })
}

/// Any number of statements, which PostgreSQL runs in one transaction unless they say otherwise.
fn execute_raw(pool: &str, sql: &str) -> Result<f64, Error> {
    pools::with_connection(pool, async |connection| {
        let result = sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(connection)
            .await?;
        Ok(result.rows_affected() as f64)
    })
}

/// Returns the names of the `columns`, and the `rows` with a list of values each, in the same order. With `only_first`, there is one row at most.
/// Without a row, there are no names either.
fn fetch(pool: &str, sql: &str, parameters: Data, only_first: bool) -> Result<Data, Error> {
    pools::with_connection(pool, async |connection| {
        let query = query(connection, sql, &parameters).await?;
        let rows = if only_first {
            Vec::from_iter(query.fetch_optional(connection).await?)
        } else {
            query.fetch_all(connection).await?
        };
        let columns = rows.first().map(PgRow::columns).unwrap_or_default();
        let columns = columns.iter().map(|column| column.name().into());
        let columns = Data::List(columns.collect());
        let rows: Result<Vec<_>, _> = rows.iter().map(values_of).collect();
        Ok(Data::Map(
            [
                ("columns".to_owned(), columns),
                ("rows".to_owned(), Data::List(rows?)),
            ]
            .into(),
        ))
    })
}

fn values_of(row: &PgRow) -> Result<Data, Error> {
    let values = (0..row.len()).map(|index| values::value(row, index));
    Ok(Data::List(values.collect::<Result<_, _>>()?))
}

async fn query<'q>(
    connection: &mut PgConnection,
    sql: &'q str,
    parameters: &Data,
) -> Result<Query<'q, Postgres, PgArguments>, Error> {
    let mut arguments = arguments_for(connection, sql, parameters).await;
    if let Err(Error::Parameter { .. }) = arguments {
        // The types can be from before a table has changed.
        connection.clear_cached_statements().await?;
        arguments = arguments_for(connection, sql, parameters).await;
    }
    // Not `query_with` of a prepared statement: that knows the columns from before, also after a table has changed.
    Ok(sqlx::query_with(AssertSqlSafe(sql), arguments?))
}

/// PostgreSQL says which types the parameters have. A connection keeps what it has prepared, so it asks once for each text.
async fn arguments_for(
    connection: &mut PgConnection,
    sql: &str,
    parameters: &Data,
) -> Result<PgArguments, Error> {
    let statement = connection.prepare(AssertSqlSafe(sql).into_sql_str());
    values::arguments(&statement.await?, parameters.items())
}
