# Give each app a database

Date: 2026-12-28

## Status

Proposed

## Context

App developers want [a space in PostgreSQL that no other app can read](../requirements/features/023-keep-an-apps-data-private.feature). An app can send any SQL, so we cannot
check what it reads: PostgreSQL has to refuse it.

Today's NeoCloud gives [each app a login and a schema](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neocloud/requirements/decisions/017-run-each-apps-sql-as-its-own-login.md), all in one
database. We tried that with PostgreSQL 16. The login `b` could not read the tables of `a`, but it

- got the messages that `a` sent with `NOTIFY`, with their contents, because every login in a database can listen to all of them
- could read the code of the functions and the default values of the columns of `a`, because the system tables show them to every login

PostgreSQL has no right for `LISTEN` that we could take away, and tools need those system tables. Between databases, it keeps both apart.

## Decision

- Each app gets a login and a database of its own. The login owns the database, and no other app's login may connect to it. A new database lets nobody
  in until that is so.
- `crates/app-databases` makes both, and knows nothing of the server that uses it. The administrator that it connects as needs `CREATEROLE` and `CREATEDB`, and need not be a
  superuser.
- Nobody stores the passwords. Each start of the server gives a login a new one, when its app is opened.
- We use `sqlx`, as today's NeoCloud does.

## Consequences

- With PostgreSQL 16 on a cloud machine, a new database took about 0.07 s and 7.5 MB.
- PostgreSQL lets the login of an app have 30 connections at a time. The server uses 10 for each version of an app that runs.
- PostgreSQL shows every login the names of all logins and databases. So an app can find out which other apps there are, but nothing of what is in them.
- A connection is for one database, so apps cannot share a pool of connections. With a login for each app, they could not do so either.
- Two servers with the same PostgreSQL would take the passwords from each other. More than one server needs a password that they share.
- A login can connect to other databases of the same PostgreSQL that let every login in. So scripts must not get the password, nor choose the database.
- An app cannot use SQL to read another one's data, also if both belong to the same developer.
