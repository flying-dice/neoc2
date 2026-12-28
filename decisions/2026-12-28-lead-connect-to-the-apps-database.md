# Lead connect to the app's database

Date: 2026-12-28

## Status

Proposed

## Context

Each app has [a database of its own](2026-12-28-give-each-app-a-database.md), and scripts query with [the names of sqlx](2026-12-28-give-scripts-sqlx.md), which begin with `PgPool::connect(url)`. On NeoCloud an app must
not see the address or the password, and must not reach any other server. But the same folder has to run with `neoc`, where the script does give an address.

`serve` had the same question, and [NeoCloud ignores the address there](2026-12-28-serve-apps-as-openresty-does.md).

## Decision

- **`connect` returns the pool of the app's database, whatever address it gets.** So there is no name of NeoCloud in scripts.
- **The server has `sqlx-module` built in, without its own `connect`.** Nothing in a VM can open another connection, also if a script calls the native functions itself. The pool behind a key can only be used by
  who has the key, which is random.
- **`@sqlx` is a name that the server offers**, as it does `@lute`. It comes before an alias of the app, which is what `neoc` uses.
- **One pool for each app, with 10 connections**, which its VMs share. It closes after the last VM. So when a new version of an app starts, its connections know the tables as they are then.
- **The VMs of an app start one after another** when there is a database. Several that create the same table or function at once fail in PostgreSQL, also with `IF NOT EXISTS` or `OR REPLACE`. So an app that needs a
  second to start needs one for each core.

## Consequences

- `connect` does not wait for a connection, as it does in `neoc`. The server has just prepared the database, and the first query says what is wrong.
- `neocloud dev` uses `NEOCLOUD_DATABASE_URL` as the server is to do. Two servers with the same PostgreSQL must not run the same app: each gives its login a new password.
- Before one server runs apps of people who do not trust each other, two things need a limit ([#13](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/13)). Queries that wait take threads that all apps share, 512 of them. And
  the rows of a query are in the memory of the server before the limit of a VM counts them.
