# NeoCloud

Runs apps on a server, on `luau-vm`, the crate that `neoc` uses too. The spec is in [features](features/) with the tag `@neocloud`.
The [contract of the command line](../docs/command-line.md) says which streams and statuses `neocloud` has.

## Now

`neocloud dev FOLDER` [answers requests with one app](features/024-open-an-app-at-a-url.feature) at `http://127.0.0.1:8080/apps/NAME/`. `--listen ADDRESS` or `NEOCLOUD_LISTEN` changes the address.
An app is a Lute program that calls `serve` of `@lute/net/server`:

```lua
require("@lute/net/server").serve(function(request)
	return "<h1>Hello</h1>"
end)
```

Apps get some of Lute's library as `@lute`, and `@sqlx`. These are part of NeoCloud, which selects them for all apps, and no app can change it.
Some of Lute's `@std` is there too, but only if NeoCloud was [built with it](../crates/neocloud/BUNDLE.md). The alias `@std` belongs to NeoCloud either way, so an app
that brings its own copy needs [another alias](features/024-open-an-app-at-a-url.feature) for it.
`neoc` has no `@lute` itself. To run the same folder with it, the project needs [the packages with Lute's library](../docs/command-line.md#coming-from-a-neoc-with-lute-built-in).

The server owns the cores, [as OpenResty does](../decisions/2026-12-28-serve-apps-as-openresty-does.md): an app has one VM for each core, and each request is a task in one of them.

`neocloud serve` answers with [all apps that are deployed to it](features/027-deploy-an-app.feature) through its API, and [keeps them in PostgreSQL](../decisions/2026-12-28-keep-deployed-apps-in-postgresql.md):

```sh
export NEOCLOUD_DATABASE_URL=postgres://USER:PASSWORD@localhost/neocloud NEOCLOUD_API_TOKEN=TOKEN
neocloud serve
```

Once it says where it is, this deploys the folder `hello`. The archive is a file first, so that nothing is sent if `tar` cannot read all of the folder:

```sh
tar -czf hello.tar.gz -C hello . &&
  curl --fail-with-body --data-binary @hello.tar.gz -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/apps/hello/deployments
```

A new version takes over [without an outage](features/029-release-and-roll-back-an-app.feature), and the server keeps the last 20. This lists them, and goes back to version 3:

```sh
curl -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/apps/hello/deployments
curl --fail-with-body --json '{"version": 3}' -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/apps/hello/rollback
```

[Write a client for NeoCloud](../docs/neocloud-api.md) is the contract of this API, with its refusals and what to do when a server lacks an operation. [From the NeoCloud before this one](../docs/neocloud-parity.md)
says what has changed since, and what is still to come.

**Before you update a server from before there were versions, make a backup of its database.** The new one changes it when it starts, and the old one cannot use it any more then.

The apps of one server are [kept apart as it runs](features/028-host-many-apps.feature): a broken one does not take down the rest.

With the address of a PostgreSQL in `NEOCLOUD_DATABASE_URL`, an app has [a database](features/026-store-data-in-an-app.feature) that [no other app can read](features/023-keep-an-apps-data-private.feature), and
[queries it](features/025-query-postgresql.feature) as with `neoc`:

```lua
local sqlx = require("@sqlx")
local pool = sqlx.PgPool.connect("postgres://localhost/shop") -- on NeoCloud, always the app's own
local row = sqlx.query("SELECT name FROM users WHERE id = $1"):bind(7):fetch_one(pool)
```

The server [takes no message of more than 16 MiB from PostgreSQL](features/026-store-data-in-an-app.feature), such as a row with a large value. This is for each of an app's 10 connections, so about
160 MiB can be on the way, besides rows.
