//! The native module behind `luau/init.luau`, which gives scripts a part of the crate `sqlx` with its own names.
//!
//! What scripts cannot hold yet, such as a pool of connections, stays here and has a key. `init.luau` keeps the keys to itself.

mod error;
mod json;
mod pools;
#[cfg(all(test, unix))]
#[path = "../../app-databases/tests/features/server.rs"]
mod server;
mod statements;
#[cfg(all(test, unix))]
mod tests;
mod values;

use futures_util::TryStreamExt;
use neoc_module::{Data, Module};
use sqlx::{
    AssertSqlSafe, Column, Executor, Postgres, Row, SqlSafeStr,
    postgres::{PgArguments, PgConnection, PgRow},
    query::Query,
};

pub use error::Error;
pub use pools::Pool;
pub use statements::Statement;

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
    pools::with_connection(pool, async |connection, _| {
        let query = query(connection, sql, &parameters).await?;
        let result = query.execute(connection).await?;
        Ok(result.rows_affected() as f64)
    })
}

/// Any number of statements, which PostgreSQL runs in one transaction unless they say otherwise.
fn execute_raw(pool: &str, sql: &str) -> Result<f64, Error> {
    pools::with_connection(pool, async |connection, _| {
        let result = sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(connection)
            .await?;
        Ok(result.rows_affected() as f64)
    })
}

/// Returns the names of the `columns`, and the `rows` with a list of values each, in the same order. With `only_first`, there is one row at most.
/// Without a row, there are no names either.
fn fetch(pool: &str, sql: &str, parameters: Data, only_first: bool) -> Result<Data, Error> {
    pools::with_connection(pool, async |connection, most_bytes| {
        let query = query(connection, sql, &parameters).await?;
        let mut stream = query.fetch(connection);
        let mut rows = Rows::default();
        let mut problem = None;
        // To the end in any case: PostgreSQL can still refuse what the statement has written, and that is what the script has to know then.
        while let Some(row) = stream.try_next().await? {
            let is_wanted = !only_first || rows.rows.is_empty();
            if is_wanted && problem.is_none() {
                problem = rows.add(&row, most_bytes).err();
            }
        }
        problem.map_or_else(|| Ok(rows.into_data()), Err)
    })
}

#[derive(Default)]
struct Rows {
    columns: Vec<Data>,
    rows: Vec<Data>,
    bytes: usize,
}

impl Rows {
    fn add(&mut self, row: &PgRow, most_bytes: usize) -> Result<(), Error> {
        self.bytes += bytes_of(row)?;
        if self.bytes > most_bytes {
            return Err(Error::TooManyBytes(most_bytes));
        }
        if self.rows.is_empty() {
            let names = row.columns().iter().map(|column| column.name().into());
            self.columns = names.collect();
        }
        self.rows.push(values_of(row)?);
        Ok(())
    }

    fn into_data(self) -> Data {
        let columns = ("columns".to_owned(), Data::List(self.columns));
        let rows = ("rows".to_owned(), Data::List(self.rows));
        Data::Map([columns, rows].into())
    }
}

/// About what it takes until a script has it. Also without columns, there is a list for it.
fn bytes_of(row: &PgRow) -> Result<usize, Error> {
    // Once as `Data`, and once as `neoc-module` hands it over.
    const ITEM: usize = 2 * size_of::<Data>();
    let mut bytes = ITEM;
    for index in 0..row.len() {
        let value = row.try_get_raw(index)?;
        bytes += ITEM;
        // `NULL` has no bytes.
        bytes += value.as_bytes().map_or(0, <[u8]>::len);
    }
    Ok(bytes)
}

fn values_of(row: &PgRow) -> Result<Data, Error> {
    // `collect` would make room for four at least.
    let mut values = Vec::with_capacity(row.len());
    for index in 0..row.len() {
        values.push(values::value(row, index)?);
    }
    Ok(Data::List(values))
}

/// PostgreSQL says which types the parameters have.
async fn query<'q>(
    connection: &mut PgConnection,
    sql: &'q str,
    parameters: &Data,
) -> Result<Query<'q, Postgres, PgArguments>, Error> {
    let statement = connection.prepare(AssertSqlSafe(sql).into_sql_str());
    let arguments = values::arguments(&statement.await?, parameters.items())?;
    Ok(sqlx::query_with(AssertSqlSafe(sql), arguments))
}
