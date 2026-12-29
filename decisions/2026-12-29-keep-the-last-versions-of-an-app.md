# Keep the last versions of an app

**Status:** Proposed

## Context

Operators have to undo a bad release without the files of the one before
([#12](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/12)). [Deployed apps are in PostgreSQL](2026-12-28-keep-deployed-apps-in-postgresql.md), but only the last version of each. A new version already starts beside the
old one, which answers the requests that it has. The [NeoCloud before this one](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neocloud/requirements/decisions/026-keep-every-revision-named-by-its-content.md)
kept all versions for ever, by a digest of their content.

## Decision

- **A version is a deployment that ran, with a number for each app.** It never changes, and keeps its number in a rollback. Numbers are easy to say and to compare, a digest is not.
- **A rollback names its version.** An "undo" without a number would go back and forth when it is sent twice.
- **A rollback is a deployment whose files come from PostgreSQL.** Both start the version, keep it as the live one, and then give it the requests, with the same code and the same failures. So no version
  is kept running for a rollback, which would take the memory of its VMs all the time.
- **Which version is live is the order in which versions went live.** The last one runs after a restart. The same order says what to delete, so the version that was live before is always there.
- **20 versions are kept**, counted by that order. An app has at most 8 MiB, so that is up to 160 MiB in PostgreSQL. Only a deployment deletes, in the transaction that keeps the new version.
- **Data is not rolled back.** What users have entered since would be lost.

## Consequences

- An app has to change its tables in steps, so that two versions can use them. Only the version that was live before is likely to suit them.
- 20 bad releases that all start push out the last good one. No version goes because of its age, so an app that is seldom released keeps its way back.
- The list says when each version last went live, but not each time that it did.
- A rollback does not hold back the next deployment, and does not ask whether somebody else has deployed since.
- An app that is removed and deployed again starts at 1.
- A database from before this is changed when the server starts, in one transaction. A server from before this then refuses to start with it, so the way back to such a server is a backup
  from before. If it started, it would find no apps, and keep new ones where a newer server does not look.
- If there are apps of an older server beside the versions all the same, the server does not start and changes nothing. Only the operator knows which ones count.
- The list of versions waits for a change that runs, so that it never mixes two states. An operator who looks during a deployment waits for its end.
