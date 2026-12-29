# Write a client for NeoCloud

This is what a client of `neocloud serve` can rely on, whether it is a script, a terminal program, a console or an MCP server. [NEOCLOUD.md](../requirements/NEOCLOUD.md)
says how to start a server. Coming from the NeoCloud before this one? See [what has changed](neocloud-parity.md).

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
- `state` is `running`, `starting` after a restart of the server, or `failed` if it did not start then.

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

### Read what is live

```sh
api "$NEOCLOUD_URL/api/apps"
api "$app/deployments"
```

### Roll back

The version keeps its number. Data of the app does not go back. Going back to the version that is live starts it anew, so its `main.luau` runs again, with all that this writes.

```sh
api --json '{"version": 1}' "$app/rollback"
curl --silent --fail-with-body --write-out '\n' "$NEOCLOUD_URL/apps/contract-example/"
```

## Refusals

A refusal is `{"error":"..."}`. The text is for people and can change, so show it, and decide by the status:

| Status | Meaning | What to do |
| --- | --- | --- |
| 400 | No app can have this name, the body names no version, or it broke off | Correct the request |
| 401 | The token is missing or wrong | Ask for another token, do not repeat |
| 404 | There is no such app, or no such version of it | List again |
| 404 or 405 with `"code":"unsupported"` | [This server has no such operation](#what-a-server-can-do) | Do without it |
| 408 | The body took more than 5 minutes | Send it again |
| 413 | The body has more than 8 MiB | Make the app smaller |
| 422 | The app does not run, or this is no archive. The version before stays live, but what `main.luau` wrote to the database stays too | Correct the app |
| 500 | PostgreSQL fails, and the server may not know whether the change was made | [Look before you repeat](#when-you-do-not-know-what-a-change-did) |
| 503 | Too many uploads at the same time | Send it again later |

What is between client and server can answer too, and not in JSON. So look at the status first, and do not fail over a body that is no JSON.

This release does not start, and version 1 stays live:

```sh
echo 'error("no")' > hello/main.luau
tar -czf hello.tar.gz -C hello .
refused 422 --data-binary @hello.tar.gz "$app/deployments"
refused 404 --json '{"version": 7}' "$app/rollback"
```

### When you do not know what a change did

This is so after a 500, after a 502 or 504 from what is in between, and if the connection breaks, because the server makes a change that has arrived to its end. **Then never repeat a deployment, a rollback or a removal without a person.** No request can
say "only if nothing has changed since", so a client cannot know what a second one would hit:

- Somebody else can have deployed in between. A rollback would undo that, and a removal would delete the new app with all its versions.
- `main.luau` runs before its version is live, so it can have written to the app's database although the list of versions looks as before. A second start writes again, unless the app is made for that.

So show what the server says now, and let the operator decide. Read `GET /api/apps/NAME/deployments` first, because it waits for changes under way, and then `GET /api/apps`. After a 500, both are only this
server's view, and PostgreSQL can have kept something else, such as an app that neither shows. Only once the server has started again do they say what is kept. Reads can be repeated at any time.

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

There is no list of operations and no version of the API to ask for yet. [The decision](../decisions/2026-12-29-tell-clients-what-a-server-cannot-do.md) says how later operations announce themselves, and
[#35](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/35) adds the list.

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
