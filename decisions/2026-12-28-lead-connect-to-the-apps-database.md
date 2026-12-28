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
- **An app cannot take the threads of others.** A query holds a thread of `luau-vm`, which has 512 for all native functions of a process. The VMs of an app share 10 of them, as many as it has connections. More queries wait
  without a thread, in the order in which they came. So 51 apps can have all of their queries wait in PostgreSQL before others notice.
- **A statement may take 10 seconds**, as in the NeoCloud before this one, and the rows of a query 16 MiB, because they are in the memory of the server before the limit of a VM counts them. A script can turn
  the first off for one call, and then only its own app has a connection less.
- An answer counts for the 10 until its script has it. So all answers of an app that wait have about 160 MiB at most, and about twice that if they are
  rows of one number each.
- One value can still be larger than 16 MiB for a moment: PostgreSQL sends up to 1 GB as one message, and sqlx reads all of it before the server can count it. sqlx has no limit for that. The server needs one
  before it runs apps of people who do not trust each other, which is noted [under "Next"](../requirements/NEOCLOUD.md).
