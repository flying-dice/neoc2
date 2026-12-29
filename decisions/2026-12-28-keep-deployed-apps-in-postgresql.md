# Keep deployed apps in PostgreSQL

**Status:** Proposed

## Context

An app that is deployed to NeoCloud has to be there again after a restart, and operators manage apps from scripts. PostgreSQL behind ports and adapters is given
([#10](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/10)). The [NeoCloud before this one](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neocloud/requirements/designs/002-control-api-and-mcp.md) has
an API for this, which takes an app in four forms, and can also run without a token. It then lets everyone in.

## Decision

- **The port is `Store`** in `crates/neocloud/src/deployments.rs`: save an app, name all, load one, remove one. Its adapter for PostgreSQL has one table with a row for each file, in a schema of
  its own.
- **An app is deployed once it runs and is kept, in that order.** One that does not start is never kept. If PostgreSQL fails, the app before it goes on. If only the answer to `COMMIT` is
  lost, nobody knows which app is kept, and the operator hears that. The next change waits for the end of that one, so what the operator sends last counts. Changes come one after the other.
- **A server reads the names of all apps when it starts, and then loads and starts one after the other**, because each uses all cores then. It answers requests before that is done. Each step has a time limit of its own, so
  many apps or a slow connection cannot keep the server from starting, and with it the API that removes an app. One that cannot be loaded has `failed`. While PostgreSQL is gone, all running apps go on.
- **The routes and the form of answers are those of the NeoCloud before this one**, as far as there is something to manage by now.
- **An app comes as a `.tar.gz`.** Every system and CI can make one without a tool of ours.
- **There is no API without a token.** The server does not start without one, and takes it only from the environment, as it does the address of the database with its password.

## Consequences

- To deploy needs `tar` and `curl`.
- Everyone with the token can do everything with all apps.
- Two servers on one database do not hear of each other's changes until they start again.

## Left open

- Versions of an app, and a way back to one: [#12](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/12).
- What happens to [the data of an app](2026-12-28-give-each-app-a-database.md) that is removed. Until that is decided, it stays.
