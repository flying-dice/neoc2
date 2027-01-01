# NeoCloud

Runs apps on a server, on `luau-vm`, the crate that `neoc` uses too. The spec is in [features](features/) with the tag `@neocloud`.
The [contract of the command line](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html) says which streams and statuses `neocloud` has.

## Now

`neocloud init` [writes a first app](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#start-a-project), and never changes a file that is there. This one answers at `http://127.0.0.1:8080/apps/hello/`, and needs no database:

```sh
neocloud init hello
neocloud dev hello
```

`neocloud dev FOLDER` [answers requests with one app](features/024-open-an-app-at-a-url.feature) at `http://127.0.0.1:8080/apps/NAME/`. `--listen ADDRESS` or `NEOCLOUD_LISTEN` changes the address.
It [runs each change that you save](features/038-see-each-change-of-an-app-at-once.feature) at the same URL. If one fails, it says why, and the last version that worked goes on.

There are two kinds of apps, and a `neocloud.json` at the top of the folder decides which one it is:

| | With `neocloud.json` | Without |
| --- | --- | --- |
| Starts with | `on_request` of `@neocloud/http` | `serve` of `@lute/net/server` |
| Modules | The `@neocloud` modules that it names | `@lute`, `@sqlx` and maybe `@std`, the same for all apps |
| `public/` | The server answers with its files | Does nothing |

### Apps with a manifest

Such an app [gets only what it names](features/034-give-an-app-only-what-it-names.feature). This one keeps fruits in [its own database](features/035-use-neocloud-resources.feature). `fruits/neocloud.json`:

```json
{ "app": "fruits", "apis": ["@neocloud/http", "@neocloud/sql"] }
```

`fruits/main.luau`:

```lua
local http = require("@neocloud/http")
local sql = require("@neocloud/sql")

-- Each VM does this when it starts, and the lock lets one after the other.
sql.batch({
	{ sql = "SELECT pg_advisory_xact_lock(1)" },
	{ sql = "CREATE TABLE IF NOT EXISTS fruits (id serial PRIMARY KEY, name text NOT NULL)" },
})

http.on_request(function(request)
	local id = tonumber(string.match(request.path, "^/api/fruits/(%d+)$"))
	if request.path == "/api/fruits" and request.method == "GET" then
		return sql.query("SELECT id, name FROM fruits ORDER BY id")
	elseif request.path == "/api/fruits" and request.method == "POST" then
		local name = request:json():get("name")
		local rows = sql.query("INSERT INTO fruits (name) VALUES ($1) RETURNING id, name", { name })
		return http.response(201, rows:get(1))
	elseif id and request.method == "PUT" then
		local name = request:json():get("name")
		local rows = sql.query("UPDATE fruits SET name = $2 WHERE id = $1 RETURNING id, name", { id, name })
		return rows:get(1) or http.response(404, { error = "Not found" })
	elseif id and request.method == "DELETE" then
		return { deleted = sql.exec("DELETE FROM fruits WHERE id = $1", { id }) }
	end
	return http.response(404, { error = "Not found" })
end)
```

```sh
export NEOCLOUD_DATABASE_URL=postgres://USER:PASSWORD@localhost/neocloud
neocloud dev fruits
```

```sh
curl --json '{"name": "Pears"}' http://127.0.0.1:8080/apps/fruits/api/fruits
curl -X PUT --json '{"name": "Plums"}' http://127.0.0.1:8080/apps/fruits/api/fruits/1
curl http://127.0.0.1:8080/apps/fruits/api/fruits
curl -X DELETE http://127.0.0.1:8080/apps/fruits/api/fruits/1
```

These are all modules that `apis` can name:

| Module | What it has |
| --- | --- |
| `@neocloud/http` | `on_request(handler)` and `response(status, body?, headers?)` |
| `@neocloud/json` | `object()`, `array()`, `decode(text)`, `encode(value)` and the value `null` |
| `@neocloud/sql` | `query(sql, params?)` gives the rows, `exec(sql, params?)` how many it changed, and `batch(statements)` runs all in one transaction or none |
| `@neocloud/kv` | `get(key)`, `put(key, value)` and `delete(key)`, for JSON values of this app |
| `@neocloud/env` | `get(name)`, for [the settings and secrets of the operator](#decide-what-an-app-may-use), and then the `vars` of the manifest, which are for values that anyone with the source may read |
| `@neocloud/log` | `warn(message, fields?)`, a line of JSON on stderr of the server, with the app and its version |
| `@neocloud/url` | `parse(text)`: `href`, `username`, `password`, `host`, `query` and `fragment`, or `nil` if it is no absolute URL |
| `@neocloud/uuid` | `v4()` |
| `@neocloud/unicode` | `fold(text)`, `graphemes(text)` and `grapheme_count(text)` |

- `neocloud:http` is an older way to write `@neocloud/http`, in `apis` and in `require`, and so for each of them. There are no other aliases: `@neoc/json` is refused.
- A request has `method`, `path` and `query`, and the methods `header(name)`, `param(name)`, `text()`, `json()` and `length()`.
- A handler returns a text, a table or JSON handle, a response, or `nil` for a 204. An empty table is `{}`, and `json.array()` is `[]`.
- JSON objects and arrays come as handles, also from `request:json()`, SQL and KV: objects have `get(name)` and `set(name, value)`, arrays `get(place)`, `set(place, value)` and `push(value)`, and both `len()` and `to_table()`.
  `get` leads into the same document, and `set` and `push` make a copy.
- `get` and `decode` give `nil` for a `null`. In the tables of `to_table()`, it is `json.null` instead, in arrays and objects, so it is still there when the table becomes JSON again.
  Compare with `value == json.null`: it is not `nil`, and counts as true in a condition. A table for JSON can have it anywhere, and `set`, `push`, `encode`, KV and the parameters of SQL take it too.
  To remove an item or a field from a table, use `table.remove` or `nil`.
- A JSON handle keeps each integer from -2^63 to 2^64 - 1 exactly, such as a `bigint` of PostgreSQL. Luau's numbers leave some out beyond 2^53. For one of these, such as 9007199254740993, `get`, `decode` and
  `to_table()` are an error, and never give another integer. The handle around it can still be returned or stored. To read such a number, select it as `::text`. Larger integers are rounded when they are read, as in any `f64`.
- As a parameter of SQL, a `bigint` takes a Luau number only between -2^53 and 2^53, without these two, because a larger one may have been rounded. An integer in a JSON array of parameters, such as
  `json.decode("[9007199254740993]")`, goes there exactly.
- A statement of `batch` is `{ sql = ..., params = ..., rows = true }`. Its result has `rows` with that `rows`, and `rows_affected` without it.

Beside these modules, the app has Luau's own libraries and its own files. It gets no `@lute`, `@std`, `@sqlx`, `@rust` or `@neoc`, and nothing for files of the server, its environment, processes,
Docker, terminals or outgoing connections. Naming one of these is an error, and so is any field that asks for what this NeoCloud has not, such as `exports`.

#### The registry

`kv://apps/registry` is what the desktop shows. It is the only resource that apps share, and takes both sides. The app `apps` has it and says who may use it, with `"*"` or a list of names:

```json
{
  "app": "apps",
  "apis": ["@neocloud/http"],
  "resources": { "kv": { "registry": { "share": ["fruits"] } } },
  "resource_allowlist": ["kv://apps/registry"]
}
```

Any other app names it in its own `resource_allowlist`. `apis` does not give it, and neither does `@neocloud/kv`:

```lua
local ok, problem = pcall(function()
	require("kv://apps/registry"):put("fruits", { title = "Fruits", url = "/apps/fruits/" })
end)
```

- An app can only `put` an entry under its own name. `list({ limit = 1000 })` gives the owner the entries of all deployed apps, and any other app its own.
- What a version puts there while it starts is held until that version is live. A deployment that fails leaves the entry of the version before.
- From then on, `put` counts at once, and the version before can no longer publish.
- The share is that of the live version of `apps`, and is checked each time. If `apps` comes later, `put` fails until then, so an app that publishes only when it starts has to start again, such as with a new deployment.

Only the registry waits like this. **What a version writes with SQL or KV while it starts stays, also if the deployment fails**, and the live version sees it. So changes to tables must suit both.

#### In `dev` and deployed

| | `neocloud dev` | Deployed |
| --- | --- | --- |
| Name | `app` of the manifest, or else the folder | That of the URL, which `app` must match |
| SQL | Needs `NEOCLOUD_DATABASE_URL`, or each call is an error | Always there |
| KV | Ends with the server | Stays, also after a restart, a new version or a rollback |
| Registry | Only for the app `apps` itself, since no other runs. Ends with the server | For all apps that both sides name |
| Grants | What the manifest names | What the manifest names and the operator has granted |
| `@neocloud/env` | The `vars` of the manifest | The operator's settings and secrets, and then `vars` |

The database belongs to the name of the app. So `dev` with the PostgreSQL of a server **uses the same data as the app that is deployed there**. Give it another PostgreSQL.

#### Limits

| What | Limit |
| --- | --- |
| App | 2,000 files and 8 MiB with `public/`, and 64 KiB for the manifest |
| VM | 64 MiB, and 64 MiB more for JSON values, with 127 objects and arrays in each other |
| Time | 10 seconds to get to `on_request`, and for each request and SQL statement |
| SQL | 10 calls at once for each app, and more wait. 16 MiB of rows for each call, and 100 statements in a batch |
| KV | 1,000 values and 32 MiB for each app. A key has 512 bytes, and a value 256 KiB with 100 objects and arrays in each other. There is no `list` and no `ttl` |
| Registry | 8 KiB for an entry. `list` gives 100, or up to 1,000 with `limit` |
| KV and registry | 16 calls at once for each app, and more are an error. 5 seconds for each |
| `vars` | 64, with 64 bytes for a name and 4 KiB for a value |
| Settings and secrets of the operator | 64 together for each app, with the same sizes as `vars` |
| Log | 60 lines in a minute. More are left out, and a later line says how many. A message has 1,024 bytes, and 16 fields with 64 bytes for a name and 512 for a value. Longer ones are cut |
| URL and Unicode | 64 KiB for a URL. 8 MiB for a text, of which `graphemes` gives up to 524,288 |

### Apps without a manifest

These are Lute programs:

```lua
require("@lute/net/server").serve(function(request)
	return "<h1>Hello</h1>"
end)
```

They get some of Lute's library as `@lute`, and `@sqlx`. These are part of NeoCloud, which selects them for all such apps, and no app can change it.
Some of Lute's `@std` is there too, but only if NeoCloud was [built with it](../crates/neocloud/BUNDLE.md). The alias `@std` belongs to NeoCloud either way, so an app
that brings its own copy needs [another alias](features/024-open-an-app-at-a-url.feature) for it.
`neoc` has no `@lute` itself. To run the same folder with it, the project needs [the packages with Lute's library](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#use-lute-modules).

With the address of a PostgreSQL in `NEOCLOUD_DATABASE_URL`, they [query their database](features/025-query-postgresql.feature) as with `neoc`:

```lua
local sqlx = require("@sqlx")
local pool = sqlx.PgPool.connect("postgres://localhost/shop") -- on NeoCloud, always the app's own
local row = sqlx.query("SELECT name FROM users WHERE id = $1"):bind(7):fetch_one(pool)
```

### Deploy apps

The server owns the cores, [as OpenResty does](../decisions/2026-12-28-serve-apps-as-openresty-does.md): an app has one VM for each core, and each request is a task in one of them.

`neocloud serve` answers with [all apps that are deployed to it](features/027-deploy-an-app.feature) through its API, and [keeps them in PostgreSQL](../decisions/2026-12-28-keep-deployed-apps-in-postgresql.md):

```sh
export NEOCLOUD_DATABASE_URL=postgres://USER:PASSWORD@localhost/neocloud NEOCLOUD_API_TOKEN=TOKEN
neocloud serve
```

Once it says where it is, `neocloud --server http://127.0.0.1:8080 deploy hello ./hello` deploys the folder `hello`, with the same `NEOCLOUD_API_TOKEN` in the environment. [Operate NeoCloud from the command line](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-cli.html) has this and the other commands for operators, also for CI.

The same through the API, as in the examples below, needs only `tar` and `curl`. The archive is a file first, so that nothing is sent if `tar` cannot read all of the folder:

```sh
tar -czf hello.tar.gz -C hello . &&
  curl --fail-with-body --data-binary @hello.tar.gz -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/apps/hello/deployments
```

The name in this URL is the app that it replaces, and the one in `/apps/hello/`. If the manifest names `hello`, a deployment as `hello-preview` answers 422, and `dev~hello` is no name and answers 400.
The server never deploys to another name than the one that was sent. To try a version with data, use a second server with its own PostgreSQL, and the same name. A release can also [answer a preview](#follow-releases) on the same server.

The version starts before it is kept, and gets requests only after that. If it does not start, the one before stays live.

A new version takes over [without an outage](features/029-release-and-roll-back-an-app.feature), and the server keeps the last 20. This lists them, and goes back to version 3:

```sh
curl -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/apps/hello/deployments
curl --fail-with-body --json '{"version": 3}' -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/apps/hello/rollback
```

If a release fails, even the first one, [its logs explain the reason](features/041-find-out-why-a-release-fails.feature), with the source line when available. A test request shows what any kept version
answers. One that is not live runs in isolation for it, without a database:

```sh
curl -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/health
curl -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/apps/hello/logs
curl --json '{"version": 3, "path": "/"}' -H "Authorization: Bearer TOKEN" http://127.0.0.1:8080/api/apps/hello/invoke
```

[Write a client for NeoCloud](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html) is the contract of this API, with its refusals and what to do when a server lacks an operation. See [Manage apps on a NeoCloud server](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-parity.html) for common tasks.

`neocloud mcp` lets an assistant [look at a server, and deploy or roll back an app](features/046-delegate-neocloud-tasks.feature), with the permissions of the same API. The assistant starts it and talks to it on stdin and stdout.
The server has no `/mcp`. [Connect an assistant](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-mcp.html) has the setup.

**Before you update a server from before there were versions, make a backup of its database.** The new one changes it when it starts, and the old one cannot use it any more then.

The apps of one server are [kept apart as it runs](features/028-host-many-apps.feature): a broken one does not take down the rest.

Each app that uses SQL has [a database](features/026-store-data-in-an-app.feature) that [no other app can read](features/023-keep-an-apps-data-private.feature). It stays when the app is removed, and so do its KV values.

The server [takes no message of more than 16 MiB from PostgreSQL](features/026-store-data-in-an-app.feature), such as a row with a large value. This is for each of an app's 10 connections, so about
160 MiB can be on the way, besides rows.

#### Decide what an app may use

Operators [review and grant what each app requests](features/042-decide-what-an-app-may-use.feature), and give it settings and secrets without a new release:

- The first deployment grants what the app requests. An update that requests more answers 409 and leaves the live version running until an operator grants the rest.
- Grants, settings and secrets belong to one app, and stay the same through its updates, rollbacks and restarts.
- A change is in effect when the API answers 200. It starts the live version again, so `main.luau` runs again.
- Withdrawing something that the app needs stops it. This also answers 200, with the `state` `failed`, because the withdrawal is kept.
- Grants cover the `@neocloud` modules, the registry and running without a manifest. Native code stays outside what an app can get.

[The API](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html#decide-what-an-app-may-use) has the requests, and says [where values are hidden](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html#where-values-are-hidden).

##### Keep secrets

PostgreSQL has secrets encrypted with `NEOCLOUD_SECRET_KEY`, each bound to its app and name. Plain settings are readable there, so send anything confidential as a secret. Create the key once, as 64 hexadecimal digits in a file that only
you can read. This keeps a file that is already there:

```text
(umask 077; set -C; openssl rand -hex 32 > neocloud-secret-key)
```

Give it to the server at each start, from this file or a secret manager:

```text
export NEOCLOUD_SECRET_KEY="$(cat neocloud-secret-key)"
neocloud serve
```

Use a value of its own, separate from `NEOCLOUD_API_TOKEN`: the server refuses to start if they are the same. It needs the key only for secrets, so apps without them run without it.

**Back up the key before you store the first secret**, in a secret manager or offline, and apart from the backups of PostgreSQL. Whoever has both can read the secrets. The key is the only way to decrypt them, so also keep the originals
where they were issued or in a secret manager.

##### Restore a server

A restore needs a backup of the whole PostgreSQL, with the schema `neocloud` and the databases of the apps, and the `NEOCLOUD_SECRET_KEY` that was in use when it was made.

1. Restore PostgreSQL, and start the server with that key.
2. Read `GET /api/apps/NAME/access` for each app. A restored app is ready when `state` is `running` and `problem` is `null`.
3. Compare grants, settings and secrets with your records. The backup brings back those of its time, so withdraw again what you have withdrawn since, and send rotated secrets again.

With a missing or different key, each app that reads secrets is `failed`, and `problem` says why. The encrypted values stay as they are, so starting the server with the right key brings these apps back. If the key is lost, create a new
one and send the secrets again, as for [a new key](#replace-the-key).

##### Rotate settings and secrets

1. Create the new credential where it is issued, and keep the old one valid.
2. Send the new value under the same name with `POST /api/apps/NAME/access`.
3. Check that the answer is 200 with the `state` `running`, and that the app works.
4. Revoke the old credential once requests that were under way have ended.

If no answer arrives, or a 500, 502 or 504, keep the old credential valid and do not simply send the value again: the name can belong to another app by now, and each secret starts the app again.
[Check both first](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html#when-you-do-not-know-what-a-change-did).

If the answer says that the app stopped with the new value, send the old one again, which starts it. A rollback of the app keeps the new value. For a plain setting, steps 2 and 3 are enough.

##### Replace the key

Secrets stay encrypted with the key that they were sent with, so a new key needs each of them again. Plan for an outage of the apps that read secrets:

1. Note the names of the secrets of each app from `GET /api/apps/NAME/access`, and have all their values ready. The API returns names only.
2. Back up PostgreSQL, and create and back up the new key under another file name.
3. Start the server with the new key. Apps that read secrets are `failed` until the next step.
4. For each app, send **all its secrets in one change**, and check that its `state` is `running`.
5. Keep the old key for as long as you keep backups that were made with it.

If the old key may have leaked, rotate the secrets themselves too.

#### Follow releases

An app can [follow the releases of a repository on GitHub](features/043-follow-the-releases-of-an-app.feature). The server fetches a public release when it is told to, or takes the archive from CI:

- The first release of a source waits for an operator, who can preview it and then promotes exactly that content from that source, with all that it asks for.
- Later ones wait too, or take over by themselves with `automatic`. One that asks for more than the live version has always waits.
- The live version goes on until the next one has started. A release that is announced again is not deployed again, and does not replace a newer one.
- A pin keeps the app on one release, and a rollback pauses automatic updates until an operator resumes them or promotes a release.

[Follow the releases of an app](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-releases.html) has the requests, from the first installation to a rollback.

#### Many cores and little address space

On Linux, glibc reserves address space for many threads, which is far more than the memory that they use. With many cores and a limit on address space, such as `ulimit -v`, the server can
run out of it when the first app uses SQL. Fewer arenas and threads of the server helped with 4 GB on 16 cores:

```sh
MALLOC_ARENA_MAX=2 TOKIO_WORKER_THREADS=3 neocloud serve
```

NeoCloud sets neither itself. Without such a limit, leave them out: they can make a busy server slower. An app still has one VM for each core.
