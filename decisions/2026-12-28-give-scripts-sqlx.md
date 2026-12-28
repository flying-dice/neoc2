# Give scripts sqlx

Date: 2026-12-28

## Status

Proposed

## Context

Apps need [SQL](../requirements/features/025-query-postgresql.feature). Lute has nothing for PostgreSQL, and [what scripts see is Lute's or Rust's](2026-12-26-be-lutes-runtime-extended-by-rust.md), so
it has to be a Rust crate. An app also has to run with plain `neoc`, and the owner wants what is not in Lute as modules and not as features of `neoc`.

The bindgen cannot offer such a crate as it is. We tried four:

| Crate | Queries with parameters | Why not |
|---|---|---|
| `postgres` | none | they take `&[&dyn ToSql + Sync]` |
| `tokio-postgres` | none | they are `async`, and the caller chooses types |
| `sqlx` | none | `Pool` has a type parameter for the database, and the bindgen has only `Item` for it |
| `deadpool-postgres` | none | as for `tokio-postgres` |

Today's NeoCloud and the module `sqlx_postgres` of the old neoc both use `sqlx`, with names of their own such as `sql.exec`.

## Decision

- Scripts get [the names of `sqlx`](https://docs.rs/sqlx/0.9), so its documentation holds for them: `sqlx.query("…"):bind(7):fetch_all(pool)`. What is there does what it does in Rust, and a place in a row counts
  from 0.
- It is a [native module](2026-12-25-let-native-modules-only-describe-themselves.md) in `crates/sqlx-module`, with a file of Luau on top that makes the objects. `neoc` loads it as any other.
  The server is to have the same library built in.
- PostgreSQL says which type each parameter has, and the module makes that from the script's value. In Rust, the type of the value says it, but a script has only one type for all numbers.
- A whole number that would lose digits is an error, in both directions, [as everywhere](2026-12-23-calculate-with-integers-exactly-or-not-at-all.md). A fraction such as `0.1` becomes the nearest `float4`,
  as in PostgreSQL.
- A transaction that a call leaves open is undone when its connection goes back to the pool. In Rust it would stay open for whoever gets the connection next.
- Other types go through a cast to `text` in the SQL, as in the old neoc's module.

## Consequences

- A query that waits holds one of the [512 threads](../crates/luau-vm/src/native.rs) that all native modules share. So many slow queries of one app can make another one wait. The server
  needs a way to start a call and hear when it is done, before it hosts many apps.
- There are no transactions over several calls yet. If the script stops in the middle of one, its connection has to come back, and a native module cannot have objects that notice this. Until then,
  `raw_sql` runs several statements in one transaction, without parameters.
- A connection remembers for each SQL text which types the parameters have, for 30 minutes at most. After a column has got another type of number, `float8` instead of `float4` for example, a connection
  can still send the old type, and PostgreSQL then converts the value as for any assignment. Asking anew for each query would make a small one take twice as long (0.5 instead of 0.2 ms). A value that
  does not fit the remembered type makes the module ask anew.
- A pool stays until the process ends. Two calls of `connect` with one address give the same.
- As in Rust, `connect` tries again for 30 seconds if nothing listens at the address, and then says only that the pool timed out.
- The module cannot use TLS, so it is for a PostgreSQL on the same machine or in a network that you trust. It connects without TLS if the server allows that.
- Nothing publishes it as a package yet.
