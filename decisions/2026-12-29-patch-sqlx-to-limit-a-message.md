# Patch sqlx to limit a message

Date: 2026-12-29

## Status

Proposed

## Context

All apps of a server share its memory. PostgreSQL can send a value of up to 1 GB, and `sqlx-postgres` 0.9.1 makes room for a whole message as soon as it knows its length. Our limit for
[the rows of a query](../requirements/features/026-store-data-in-an-app.feature) only counts what has arrived. So one query of one app could take the memory of all others.

sqlx has no limit to set and takes no connection of ours, and we found no setting of PostgreSQL that limits what a query returns.
[Go's pgx has such a limit](../.journal/2026-12-29-consult-patching-sqlx.md): it looks at the length first, and closes the connection.

| Option | Why not |
|---|---|
| A fork of sqlx in a repository of its own | One more public repository to look after, for a few lines |
| A relay between sqlx and PostgreSQL that looks at the lengths | It reads the protocol a second time, copies all data once more, and cannot work with TLS |
| SQL of ours around each query that measures its values | It changes what `RETURNING`, `WITH` and the order of rows do |
| An own driver, or another crate | sqlx is [what scripts see](2026-12-28-give-scripts-sqlx.md) |

## Decision

- **`vendor/sqlx-postgres` is a copy of the crate with a small patch**, used through `[patch.crates-io]`. It adds `PgConnectOptions::max_message_size`, which is off unless a program sets it.
- **The length is checked before there is room for the message.** This holds for all that PostgreSQL sends: rows, errors and notices.
- **A connection with a message that is too large is closed.** To read on until its end would keep the connection busy for up to 1 GB that nobody wants.
- **Only the apps of NeoCloud have the limit**, 16 MiB as for the rows of a query. Scripts that run with `neoc` have none, as before.
- **The version of sqlx is pinned**, and [a note beside the copy](../vendor/sqlx-postgres.md) says where it comes from, how to see the patch alone, and how to upgrade.

## Consequences

- The limit is one for each connection. With 10 connections, an app can have about 160 MiB on the way, besides the rows that its queries have collected.
- A script cannot tell whether a statement whose answer was refused has changed something: PostgreSQL may have finished it before the connection closed. The error says so, and nothing tries again.
- Each upgrade of sqlx, also one for security, needs the patch again. If the patch is not in use, `sqlx-module` does not compile.
- `cargo` does not tell of new versions of the copy, so whoever upgrades sqlx has to think of it.
- The way out is that sqlx has such a limit itself. To offer it there is public, so the owner decides that.
