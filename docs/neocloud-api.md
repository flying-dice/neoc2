---
title: Write a client for NeoCloud
description: Use authenticated requests and interpret NeoCloud responses.
editorial:
  status: existing
  kind: reference
  section: Commands and contracts
  audience: Client developers
  reviewer: luna
---

# Write a client for NeoCloud

This is what a client of `neocloud serve` can rely on, whether it is a script, a terminal program, a console or an MCP server. [NEOCLOUD.md](../requirements/NEOCLOUD.md)
says how to start a server, and [the operator guide](neocloud-cli.md) how to use this API through the `neocloud` command. Coming from the NeoCloud before this one? See [what has changed](neocloud-parity.md).

The examples are one script, from top to bottom. The [tests](../requirements/features/030-write-a-client-for-neocloud.feature) run it against a real server and PostgreSQL. To try it
yourself, start a server for that with an empty database, and **not one that others use**: the example deploys and removes an app `contract-example`. Put it in a file and run it with `sh`, with `NEOCLOUD_URL`,
such as `http://127.0.0.1:8080`, and `NEOCLOUD_TOKEN` in the environment. If there is such an app already, it stops before it changes anything. It needs curl 7.82 or newer.

## Connect

Every request brings the token of the server, `NEOCLOUD_API_TOKEN`, as `Authorization: Bearer TOKEN`. There is one token, and whoever has it can do everything. Without it, each
path under `/api/` answers 401, whether it exists or not.

Others on the same computer can see the arguments of a program, so keep the token out of them. Curl can read it from a file. Here that is in a new folder, which only you can read and which goes
however the script ends:

```sh
set -eu
work=$(mktemp -d)
work=$(cd "$work" && pwd) # in case that TMPDIR is relative
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
cd "$work"
printf 'Authorization: Bearer %s\n' "$NEOCLOUD_TOKEN" > token-header
api() {
  curl --silent --fail-with-body --write-out '\n' --header @token-header "$@"
}

# Takes the status that a refusal has to have, and then what `api` takes.
refused() {
  expected=$1
  shift
  code=0
  status=$(api --output refusal.json --write-out '%{http_code}' "$@") || code=$?
  # Curl ends with 22 for a refusal, and with others if the network fails.
  if [ "$code $status" != "22 $expected" ]; then
    echo "expected $expected, and got $status (curl ended with $code)" >&2
    exit 1
  fi
  cat refusal.json
  echo
}

app="$NEOCLOUD_URL/api/apps/contract-example"
refused 404 "$app/deployments" > /dev/null # or there is such an app already
```

The server has no HTTPS of its own. If it is on another computer, put something with HTTPS in front, or the token can be read on the way.

## The five operations

| Request | Success | Answer |
| --- | --- | --- |
| `GET /api/apps` | 200 | `{"apps":[APP, ...]}`, by name |
| `POST /api/apps/NAME/deployments`, with a `.tar.gz` | 201, once it runs | `APP`, with its new version |
| `GET /api/apps/NAME/deployments` | 200 | `{"deployments":[VERSION, ...]}`, the newest first |
| `POST /api/apps/NAME/rollback`, with `{"version":3}` | 200, once it runs | `APP`, with that version |
| `DELETE /api/apps/NAME` | 204 | nothing |

`APP` is `{"name":"hello","path":"/apps/hello/","state":"running","version":3}`:

- `path` is where the app answers, on the same server.
- `state` is `running`, `starting` after a restart of the server, or `failed` if it did not start then or [a change of its access](#decide-what-an-app-may-use) stopped it.

`VERSION` is `{"deployed_at":"2026-12-29T04:47:06Z","live":true,"live_at":"2026-12-29T04:47:06Z","version":3}`:

- `version` is a whole number from 1. It belongs to one app, and never gets other files. An app that is removed starts at 1 again.
- `live` is true for one of them. `live_at` is when it last became the live one. Times are in UTC.

Ignore fields that you do not know, because later servers can add some. Show a `state` that you do not know as it is.

### Deploy

Make the archive a file first, and stop if `tar` fails, as `set -e` does here. Through a pipe, half of the app would be deployed.

```sh
mkdir hello
echo 'require("@lute/net/server").serve(function() return "one" end)' > hello/main.luau
tar -czf hello.tar.gz -C hello .
api --data-binary @hello.tar.gz "$app/deployments"

echo 'require("@lute/net/server").serve(function() return "two" end)' > hello/main.luau
tar -czf hello.tar.gz -C hello .
api --data-binary @hello.tar.gz "$app/deployments"
```

The first deployment of an app grants what it requests. A later version that requests more answers 409 until an operator [grants it](#decide-what-an-app-may-use), and the live version goes on.

#### Create a new app only

`POST /api/apps/NAME/deployments` replaces an app that has the name already. To make sure that an app is new, send the same archive to `POST /api/apps/NAME/create`:

```text
api --data-binary @hello.tar.gz "$app/create"
```

It answers like a deployment, with 201 and `APP`. If the name is taken, it answers **409 and changes nothing**. The server checks this when the change has its turn, so of two clients that create the same name at once, only one succeeds. A
look at the list of apps before a deployment cannot promise that. An app that is starting or has failed has its name too, and so does one that only has [a source of releases](#follow-releases).

Offer this only if [the capabilities](#what-a-server-can-do) name `POST /api/apps/{app}/create`. **Do not fall back to a deployment on an older server**, because that could replace the app of somebody else.

#### Replace only the app that you have seen

Between your look at an app and its replacement, somebody can change it, remove it, or create another one with its name. A deployment replaces whatever is there then, and brings a removed app back with all that it requests.
`POST /api/apps/NAME/replace` takes the same archive, but replaces the app only as you have seen it. The header `X-NeoCloud-Revisions: 1` adds a `revision` to each `APP` in the list of apps:

```text
api --header 'X-NeoCloud-Revisions: 1' "$NEOCLOUD_URL/api/apps"
```

Send the one of your app with the archive, without quotes around it:

```text
api --header "X-NeoCloud-Revision: $revision" --data-binary @hello.tar.gz "$app/replace"
```

- A `revision` is an opaque text of 32 lowercase hexadecimal digits. Without the first header, the list has none.
- An app gets a new one with each deployment, rollback, promoted release and start, also when an access change or a restart of the server starts it. None comes again, even for an app with the same name and version.
- The answer is that of a deployment, with 201 and `APP`. If the app is gone or has another revision, it is **409, and nothing has changed**. The server checks this when the change has its turn.
- If the second header is missing, is there twice or has no revision, the answer is 400.

Keep the revision from when the operator chose the app, and do not take a newer one without asking again. Offer this only if [the capabilities](#what-a-server-can-do) name `POST /api/apps/{app}/replace`, and **do not fall back to a
deployment** when you promise this.

### Read what is live

```sh
api "$NEOCLOUD_URL/api/apps"
api "$app/deployments"
```

### Roll back

The version keeps its number. The app keeps its current data, grants, settings and secrets. Going back to the version that is live starts it anew, so its `main.luau` runs again, with all that this writes.

```sh
api --json '{"version": 1}' "$app/rollback"
curl --silent --fail-with-body --write-out '\n' "$NEOCLOUD_URL/apps/contract-example/"
```

## Refusals

A refusal is `{"error":"..."}`. The text is for people and can change, so show it, and decide by the status:

| Status | Meaning | What to do |
| --- | --- | --- |
| 400 | No app can have this name, the body names no version or is no test request or access change, a number is wrong, `replace` has no revision, or the body broke off | Correct the request |
| 401 | The token is missing or wrong | Ask for another token, do not repeat |
| 404 | There is no such app, or no such version of it | List again |
| 404 or 405 with `"code":"unsupported"` | [This server has no such operation](#what-a-server-can-do) | Do without it |
| 408 | The body took more than 5 minutes, or that of an access change more than 30 seconds | Send it again |
| 409 | The version of a deployment, rollback or test request needs a grant, or its secrets cannot be read. Nothing has changed | [Review its access](#decide-what-an-app-may-use), then send it again |
| 409 for `create` | The name is taken, or the app requests something that cannot be granted. Nothing has changed | Choose another name, or [deploy](#deploy) if you mean to replace that app |
| 409 for `replace` | The app is gone or has another revision, or the new version needs a grant. Nothing has changed | List the apps again and let the operator decide, or [review its access](#decide-what-an-app-may-use) |
| 409 for `invoke-isolated` | The version is live now, or it needs a grant | List the versions again, or [review its access](#decide-what-an-app-may-use) |
| 413 | The body has more than 8 MiB, an access change more than 2 MiB, or a test request more than 1 MiB | Make it smaller |
| 422 | The app does not run, or this is no archive. The version before stays live, but what `main.luau` wrote to the database stays too | Correct the app |
| 422 for an access change | A name, a value or the number of settings is outside [the limits](#settings-and-secrets), a secret would become a plain setting, or the server has no key for secrets. Nothing has changed | Correct the change, or set the key |
| 500 | PostgreSQL fails, and the server may not know whether the change was made | [Look before you repeat](#when-you-do-not-know-what-a-change-did) |
| 503 | Too many uploads at the same time, another version is tested, or the live version to test is still starting | Send it again later |

What is between client and server can answer too, and not in JSON. So look at the status first, and do not fail over a body that is no JSON.

This release does not start, and version 1 stays live:

```sh
echo 'error("no")' > hello/main.luau
tar -czf hello.tar.gz -C hello .
refused 422 --data-binary @hello.tar.gz "$app/deployments"
refused 404 --json '{"version": 7}' "$app/rollback"
```

### When you do not know what a change did

This is so after a 500, after a 502 or 504 from what is in between, and if the connection breaks, because the server makes a change that has arrived to its end. **Then never repeat a deployment, a rollback, a removal or an access change without a person.** None of these can
say "only if nothing has changed since", so a client cannot know what a second one would hit:

- Somebody else can have deployed in between. A rollback would undo that, and a removal would delete the new app with all its versions.
- `main.luau` runs before its version is live, so it can have written to the app's database although the list of versions looks as before. A second start writes again, unless the app is made for that.

Sending [`create`](#create-a-new-app-only) again replaces no app, but it can also run `main.luau` a second time. Its 409 says that the name is taken, and not whether your first request or somebody else has taken it.

Sending [`replace`](#replace-only-the-app-that-you-have-seen) again with the same revision does not replace what somebody else has deployed since. Its 409 does not say whether your first request was made. After a 500, the revision can still be the same although PostgreSQL has kept the
new version, and then the second one is made too and runs `main.luau` again.

So show what the server says now, and let the operator decide. Read `GET /api/apps/NAME/deployments` first, because it waits for changes under way, and then `GET /api/apps`. After a 500, both are only this
server's view, and PostgreSQL can have kept something else, such as an app that neither shows. Only once the server has started again do they say what is kept. Reads can be repeated at any time.

For an access change, read `GET /api/apps/NAME/access` as well. It shows grants and the names of settings, but not whether a new value has arrived. Until the change is confirmed, treat a withdrawn capability as still in use and a
replaced secret as still needed.

**Do not send a secret again just because the access looks unchanged.** The request identifies the app only by name, so a different app deployed under that name since would receive the secret. Before sending it again, an operator must confirm
that this is still the same app, that neither the app nor its access has been replaced or changed since, and that `main.luau` can safely run again, because sending a secret always restarts the app. The API cannot confirm this, so automation must
stop and leave the decision to an operator.

**A change can take minutes.** Changes wait for each other, for all apps of a server. Then the app starts in one VM for each core, one after the other, and each may take 10 seconds. The work of
PostgreSQL comes on top. So a client must not give up after a few seconds. The list of versions waits too, but the list of apps does not.

## What a server can do

Servers differ in what they can do, and later ones can do more. An operation that a server does not have answers with the code `unsupported`: 404 if the path is unknown, and 405 if the path has only other
methods, which are then in the header `Allow`. An app or a version that is not there has no such code. So a client can tell "this server cannot do that" from "there is no such app":

```sh
if answer=$(api "$NEOCLOUD_URL/api/cluster"); then
  echo "$answer"
else
  case "$answer" in
    *'"code":"unsupported"'*) echo "this server shows no cluster" ;;
    *)
      echo "it failed: $answer" >&2
      exit 1
      ;;
  esac
fi
```

Send only `GET` to find out: another method could change something, and an answer to `HEAD` has no body, so also no code. Servers from before this code answer such a request with 404 and plain text, or with 405 and no body: take these for `unsupported` as well.

`GET /api/capabilities` lists every operation of the server, so a client can show exactly those. Each is a method and a path, with `{app}` and `{version}` written literally:

```sh
if api "$NEOCLOUD_URL/api/capabilities" | grep -F '"GET /api/apps/{app}/logs"' > /dev/null; then
  echo "this server has logs"
fi
```

The answer has `operations`, `server_version` and `limits`, which are `upload_bytes`, `log_entries`, `test_request_bytes` and `test_answer_bytes`. Use `operations` to decide what to offer, and `server_version` for display. A
server from before the list answers `unsupported`, and has [the five operations](#the-five-operations). [The decision](../decisions/2026-12-29-tell-clients-what-a-server-cannot-do.md) says how later
operations announce themselves.

## Decide what an app may use

Each app has its own grants, settings and secrets. They belong to the app, so they stay the same through updates, rollbacks and restarts, and two apps can use the same setting name with different values.
[The specification](../requirements/features/042-decide-what-an-app-may-use.feature) has examples of each rule.

| Request | Answer, with 200 |
| --- | --- |
| `GET /api/apps/NAME/access` | `ACCESS`, for the live version |
| `POST /api/apps/NAME/access` | `ACCESS`, once the change is kept and has been applied |

`ACCESS` names settings and secrets, and keeps their values on the server:

```json
{
  "name": "shop",
  "version": 3,
  "state": "running",
  "requested": ["@neocloud/env", "@neocloud/http"],
  "granted": ["@neocloud/env", "@neocloud/http", "@neocloud/kv"],
  "unmet": [],
  "unused": ["@neocloud/kv"],
  "settings": { "API_KEY": "secret", "MODE": "plain" },
  "pending": false,
  "problem": null
}
```

- `requested` is what the live version asks for, and `unmet` the part that still needs a grant.
- `unused` is granted and not requested by this version. A version receives only what it requests.
- `settings` has the kind of each value that an operator has set: `plain` or `secret`.
- `pending` is true while the app runs with its access from before the latest change.
- `problem` is a text or `null`. After a change, it says why the app did not start. When you read the access, it names a missing grant or a secret that cannot be read.

### Review and change grants

A capability is one of [the `@neocloud` modules](../requirements/NEOCLOUD.md#apps-with-a-manifest), `kv://apps/registry`, or `legacy` for an app without a manifest. Write modules with `@neocloud/`. Apps keep the hosted runtime's
restrictions: grants cover exactly these capabilities, and a request to grant native code, such as `@sqlx` or `@rust/std`, answers 400.

1. Before the first deployment, review `apis` and `resource_allowlist` in `neocloud.json`. That deployment grants what they request.
2. When an update answers 409, its `error` names the capabilities that it still needs. The live version goes on.
3. Grant those that you accept, and deploy the update again. You can also grant them ahead of the update.

With `api` and `app` from [Connect](#connect), this grants one capability and withdraws another:

```text
api --json '{"grant":["@neocloud/kv"],"withdraw":["@neocloud/log"]}' "$app/access"
```

Withdrawing something that the live version requests stops the app. The answer is **200, because the withdrawal is kept and in effect**, with `state` `failed`, the capability in `unmet`, and the reason in `problem`. So check
`state` as well as the status. Granting it again starts the app. A rollback to a version that needs a withdrawn capability answers 409.

The first start or access request after an update from a server without grants records what the live version of each app requests. Later versions then follow the same rules.

### Settings and secrets

An app that requests `@neocloud/env` reads both with `get(name)`. A value from the operator comes before one with the same name in the `vars` of `neocloud.json`. Secrets need
[`NEOCLOUD_SECRET_KEY`](../requirements/NEOCLOUD.md#keep-secrets) on the server.

Put the change in a file that only you can read, so that values stay out of the arguments of a program and the history of the shell. `access.json`:

```json
{ "settings": { "MODE": "fast", "OLD_MODE": null }, "secrets": { "API_KEY": "VALUE" } }
```

```text
api --json @access.json "$app/access"
```

- All fields of a change are optional, and all of it is made or none. Names that it leaves out stay as they are, and `null` removes one.
- To rotate a secret, send its new value under the same name. [Rotate safely](../requirements/NEOCLOUD.md#rotate-settings-and-secrets) has the order of steps.
- A plain setting becomes a secret when you send it in `secrets`. To make a secret plain, remove it first, and set it with a second change.
- An app can have 64 settings and secrets together. A name has up to 64 English letters, digits and `_`, and starts with a letter or `_`. A value has up to 4 KiB.
- Removing the app removes its grants, settings and secrets. A new app with that name starts without them.

### When a change takes effect

**An access change is in effect when its 200 arrives.** The server keeps the change, starts the live version again with it, and then sends it new requests. Until then, the app answers with its earlier access. Requests that are under way
can finish with that. `main.luau` runs again, with all that it writes.

- If the app cannot start with the change, the change stays and the app stops, with `state` `failed`. Correct the value or the grant with another change, which starts the app again.
- A change that alters nothing leaves the running app as it is. Sending a secret always counts as a change, also with the same value.
- Access changes wait for other changes, [which can take minutes](#when-you-do-not-know-what-a-change-did).
- Up to 16 access changes can be pending on a server, and another gets 503. Each body, of up to 2 MiB, counts towards the 64 MiB that all uploads share until its change is made or refused.

### Where values are hidden

Once an app with `@neocloud/env` has a setting or a secret from the operator, the server hides the app's own texts from operators:

| Where | What it shows |
| --- | --- |
| `GET` and `POST /api/apps/NAME/access` | Names and kinds |
| `GET /api/apps/NAME/logs` | Fixed texts, with the event, the version and the reason. `location` is left out |
| The refusal of a deployment or rollback | That the app failed, with its own text hidden |
| The output of the server | That an error or a warning happened. `print` writes nothing |
| `POST /api/apps/NAME/invoke`, for the running live version | `outcome`, `version`, `live`, `status` and `"redacted":true` |
| `GET /api/apps/NAME/deployments/VERSION/code` | The scripts as they were deployed, unchanged. They have none of these values |
| `/apps/NAME/` | What the app answers, unchanged |

**The app controls its public answers**, and what it writes to its database, its keys and values, or the registry. Review that code before you give it a secret.

## Follow releases

An app can come from the releases of a repository on GitHub. [The guide](neocloud-releases.md) has the bodies, the answers and examples from the first installation to a rollback:

| Request | What it does |
| --- | --- |
| `GET /api/apps/NAME/source` | Shows the source, the live release, the release that waits and why, and the last `problem` |
| `POST /api/apps/NAME/source` | Sets the source, a pin, and whether updates are automatic |
| `POST /api/apps/NAME/sync` | Fetches a public release, or takes the archive in the body |
| `POST /api/apps/NAME/preview` | Sends a test request to the release that waits |
| `POST /api/apps/NAME/promote` | Makes that release live, with its exact `sha256` and grants |

Each success is 200. **A sync can answer 200 although its release could not be fetched or did not start**, so check [`problem`](neocloud-releases.md#tell-success-from-failure) as well. An app without a source answers 404, and a release or
promotion that does not fit 409.

## Find out what is wrong

The `GET` requests only read. [A test request](#send-a-test-request) runs the app, with all that the app does for it:

| Request | Answer, with 200 |
| --- | --- |
| `GET /api/health` | `{"status":"ok","database":"ok","apps":{"running":1,"starting":0,"failed":0}}` |
| `GET /api/apps/NAME` | `APP`, with `problem` |
| `GET /api/apps/NAME/logs` | `{"logs":[ENTRY, ...]}`, the newest first. `?limit=10` gives fewer, from 1 to 100 |
| `GET /api/apps/NAME/deployments/VERSION` | `VERSION`, with `entry`, `apis` and `files` |
| `GET /api/apps/NAME/deployments/VERSION/code` | `{"files":[{"path":"main.luau","source":"..."}, ...]}`, by path |
| `POST /api/apps/NAME/invoke` | What came of a test request |
| `POST /api/apps/NAME/invoke-isolated` | The same, and [never from the live version](#test-in-isolation-only) |

After [the release that does not start](#refusals), this shows the server, the app with its problem, the last two entries of its logs, and a version that is not live, with its code:

```sh
api "$NEOCLOUD_URL/api/health"
api "$app"
api "$app/logs?limit=2"
api "$app/deployments/2"
api "$app/deployments/2/code"
```

- **Health** is 200 whenever the server can answer, and `status` says how it is: `ok`, or `degraded` while PostgreSQL fails to answer, when `database` is `failed`. It is about the server itself. `apps` counts the apps in each state.
- **`problem`** is the `ENTRY` of the last change of the app if that failed, and `null` once a deployment, a rollback or a start with changed access succeeds. `GET /api/apps/NAME` answers at once, also during a change.
- **`apis`** lists the modules that the manifest names, and is `null` for an app without one. `files` lists the `path` and the size in `bytes` of each file. Like the list of versions, this waits for changes.
- **`code`** has the `.luau` and `.lua` files of that version as they were deployed, so also a password that somebody wrote into one. Treat it as private: it comes with `Cache-Control: no-store`, so do not keep it either. The contents of all
  other files, such as `neocloud.json` with its `vars`, stay on the server. Values that an operator has set are in no file, so this answers the same with them. Bytes that are not UTF-8 are replaced. The files have up to 8 MiB
  together, and more as JSON, which escapes some characters. This waits for changes too.

### Logs

`ENTRY` is `{"id":4,"at":"2026-12-29T04:47:06Z","level":"error","event":"deployment_failed","version":null,"message":"...","reason":"script_error","location":{"file":"main.luau","line":1}}`:

- `event` is `deployed`, `rolled_back` or `started`, each with the level `info`, or `deployment_failed`, `rollback_failed` or `start_failed`, with `error`. While the app runs, it is `app_error`, or `app_warning`
  with the level `warn`. An access change that starts the app again is `started` or `start_failed` too.
- `version` is the number of the version, or `null` for a deployment that failed and for what an app reports before it has a number.
- `reason` explains a failure, and `location` gives the source file and line when available:

| `reason` | What to look at |
| --- | --- |
| `invalid_app` | The archive, the names of its files or `neocloud.json` |
| `not_allowed` | [The access of the app](#decide-what-an-app-may-use): a missing grant or a secret that cannot be read |
| `script_error` | The line in `location`, which is there when the error names a line of the app |
| `no_handler` | `main.luau` ended without `serve` or `on_request` |
| `start_too_slow` | It took more than 10 seconds to get there |
| `stopped` | The app closed its server, or its thread ended |
| `tag_replaced` | The version is a release whose tag [has other content now](neocloud-releases.md#roll-back) |
| `database_failed` | PostgreSQL of the server |
| `unconfirmed` | [Whether the change was made](#when-you-do-not-know-what-a-change-did) |

**The logs explain what happened, why, and at which source line when available.** They use fixed texts, which keeps passwords and what users send out of them. The full text of an error is in the refusal of the
deployment or rollback that failed, so keep that private. The full text of other errors and warnings, and what an app prints, is on the output of the server. For an error that an app without a manifest raises
for a request, send a test request to see its answer. With settings or secrets from the operator, [all of these hide the app's texts](#where-values-are-hidden).

The server keeps the last 50 changes and 50 reports of each app in memory, until it restarts or the app is removed. `id` then starts at 1 again, and a gap in `id` shows that older entries have made room. The logs also
explain a first deployment that failed: they answer 200, while `GET /api/apps/NAME` answers 404 until a deployment succeeds. The server keeps logs for up to 1,024 names, those that changed last.

### Send a test request

This asks version 2 while version 1 stays live:

```sh
api --json '{"version": 2, "method": "GET", "path": "/"}' "$app/invoke"
```

All fields are optional, but `null` is no way to leave one out, and is refused with 400. By default, `version` is the live one, `method` is `GET`, and `path` is `/`. The path starts behind the name of the app, and can have a query. `headers` is an object with texts, and `body` a text. Any other
field is refused with 400. The answer has the `version`, whether it is `live`, and an `outcome`:

| `outcome` | What else is there |
| --- | --- |
| `answered` | `status`, `headers` and `body` of the app. Up to 256 KiB of the body are shown, and `truncated` is true if there is more. `binary` is true if bytes that are not UTF-8 were replaced. As for any client, `body` is empty for `HEAD` and with the status 204 or 304 |
| `no_answer` | The `status` that a client at the URL of the app would get, and `problem` with a `message` |
| `not_started` | `problem` with `message`, `reason` and, when available, `location`, as in the logs |

When the live version runs with settings or secrets from the operator, the answer has only `outcome`, `version`, `live`, `status` and `"redacted":true`. To see its full answer, send the request to `/apps/NAME/`.

- **The live version does what it does for everyone.** A `POST` that orders something orders it. While it is still starting with the server, a test of it gets 503.
- **Any other version runs in isolation**, and so does a live version that has failed. It starts in one VM with empty keys and values of its own, answers this request, and ends, so the data of the app and the registry stay as they are.
  It runs without a database: a version whose `main.luau` uses SQL gives `not_started` here, and can still go live. One is tested at a time, and another gets 503. Its errors are on the output of the server.
  It needs the same grants as a live version, or the answer is 409. `@neocloud/env` gives it only the `vars` of its manifest, so the operator's settings and secrets stay with the running app.
  An app that asks for the registry gets one of its own for the test, whatever `apps` shares. It has only what this version puts there, and ends with the test.
- **The request goes straight to this app, inside the server.** Your token stays with the API, and the app sees the host `test.invalid`. `Authorization`, `Cookie`, `Host`, `Forwarded`, `X-Forwarded-...` and the headers of a connection
  are refused with 400, so this tests what the app answers without a login.
- Without `redacted`, the body of an answer is shown as the app gives it, so treat it as private if the app's data is. The value of `set-cookie` is `[redacted]`.
- A test can wait for changes under way.
- **Going away does not undo a test.** If the client disconnects, the server stops waiting for the answer. A version in isolation is stopped. A live version that has already taken the request can finish it, and what it changes stays. So look before
  you repeat a test that changes something.

#### Test in isolation only

A version that was not live when you chose it can be live when the request arrives, because somebody has rolled back to it. `invoke` then sends the test to the live app and its data. To rule that out, send the same body to
`POST /api/apps/NAME/invoke-isolated`:

```text
api --json '{"version": 2, "method": "POST", "path": "/"}' "$app/invoke-isolated"
```

- `version` is required, and its absence is refused with 400.
- If that version is live, whether it runs, is starting or has failed, the answer is **409, and the app gets no request**. The server checks this again after it has waited for other changes.
- Otherwise the version runs in isolation as above, and the answer is that of `invoke`, with `live` false. It stays isolated even if the version goes live during the test.

Offer this only if [the capabilities](#what-a-server-can-do) name `POST /api/apps/{app}/invoke-isolated`, and **do not fall back to `invoke`** when you promise isolation.

## Clean up

```sh
api --request DELETE "$app"
refused 404 "$app/deployments"
echo "it is gone"
```

## Check your client

`cargo test -p neocloud --test features` starts a server and a PostgreSQL of its own for each scenario. A new client is ready once it passes the same ones, with its own steps in place of the requests:

| Case | Scenario |
| --- | --- |
| The whole life of an app, with a restart | [030](../requirements/features/030-write-a-client-for-neocloud.feature): An app lives through everything a client does to it |
| No token or a wrong one | [027](../requirements/features/027-deploy-an-app.feature): Nobody gets to the API without the token. [029](../requirements/features/029-release-and-roll-back-an-app.feature): Nobody gets to the versions without the token |
| An unknown app, or a version that is not there or no number | 029: What cannot be gone back to is refused |
| A deployment that fails | 027: An app that cannot run changes nothing. 029: A release that does not start is no version |
| A rollback, also for after a restart | 029: An operator undoes a release, also for after a restart |
| PostgreSQL fails | 027: A database that does not answer holds up only the change. 029: A rollback that PostgreSQL does not keep changes nothing |
| An operation that the server does not have | 030: An operation that the server does not have is told apart from an app that is not there |
| Credentials in messages | 030: Credentials stay out of what the server says |
| Why a release fails, and whether the next one works | [041](../requirements/features/041-find-out-why-a-release-fails.feature): A failed deployment is diagnosed, and the recovery is verified |
| A test request | 041: A version that is not live gets no database in a test. 041: A test request cannot leave its app or pass for somebody |
| A new app whose name is taken | 027: A new app does not take the place of another one |
| A replacement of an app that was changed or removed | 027: A replacement takes the place only of the app that was seen. 027: A replacement does not bring back an app that was removed |
| A test that must not reach the live version | 041: An isolated test never reaches the live version |
| An update that needs a grant | [042](../requirements/features/042-decide-what-an-app-may-use.feature): An update gets no more than what was granted |
| A withdrawal that stops an app | 042: An app stops when it loses what it needs, until that is granted again |
| Settings and secrets of two apps, with a restart and a rollback | 042: Apps with the same names of settings stay apart, also after a restart and a rollback |
| Values in answers and logs | 042: The server tells no value, even if the app does |
| A release that waits, fails or is announced again | [043](../requirements/features/043-follow-the-releases-of-an-app.feature): all scenarios |
