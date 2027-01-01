# Operate NeoCloud from the command line

`neocloud` deploys and looks after the apps of a server that runs `neocloud serve`. Each command is one step that you name, so the live app changes only when you ask for it. It uses [the API](neocloud-api.md),
which explains each answer in full.

## Connect

```sh
export NEOCLOUD_URL=https://neocloud.example.com
export NEOCLOUD_API_TOKEN="$(cat neocloud-api-token)"
neocloud list
```

- `--server URL` comes before the command and wins over `NEOCLOUD_URL`, as in `neocloud --server http://127.0.0.1:8080 list`.
- The URL is that of the server alone, with HTTPS. HTTP works for a loopback address, such as `http://127.0.0.1:8080`. Leave out credentials, a query, a fragment and any path other than `/`.
- The token comes only from `NEOCLOUD_API_TOKEN`, which keeps it out of the arguments that others on the computer can see. Whoever has it can do everything on the server, so keep it in a secret manager or in a file that only you can read.

## Commands

| Command | What it does |
| --- | --- |
| `list` | Lists the apps |
| `status NAME` | Shows the state, the live version and the last problem |
| `deploy NAME FOLDER_OR_TGZ` | Deploys a folder or a `.tar.gz`, and makes it live once it has started |
| `history NAME` | Lists the versions, the newest first |
| `logs NAME [--limit N]` | Shows the latest log entries, from 1 to 100 |
| `access NAME` | Shows grants, and the names and kinds of settings |
| `setting NAME KEY` | Sets a plain setting from stdin |
| `secret NAME KEY` | Sets a secret from stdin |
| `unset NAME KEY` | Removes a setting or a secret |
| `rollback NAME VERSION` | Makes an earlier version live |
| `remove NAME --yes` | Removes the app |
| `source NAME` | Shows the release source, the live release and the candidate |
| `source NAME OWNER/REPO ASSET [--pin TAG] [--automatic] [--resume]` | Sets the release source |
| `sync NAME` | Has the server fetch a public release |
| `sync NAME OWNER/REPO ASSET TAG FILE` | Sends the archive of a release |
| `promote NAME` | Makes the candidate live that the approval on stdin names |

## Read the result

| Exit | Output |
| --- | --- |
| 0 | One line of compact JSON on stdout: the answer of the API, or `{"removed":true}` for `remove` |
| 1 | The command failed, and stderr says so |

Use stdout only after exit 0. The CLI writes its own messages for failures, and leaves out the token, values of settings and secrets, and error texts from the server. Common reasons are:

| Reason | What to do |
| --- | --- |
| Access is refused, with 401 or 403 | Check the token and the URL. A 403 can come from a proxy in front of the server |
| The app or the version is unknown, with 404 | Look at `list` or `history` |
| The app needs a grant, with 409 | Look at `access`, and [grant what you accept](neocloud-api.md#review-and-change-grants) through the API |
| The app did not start, with 422 | Look at `logs`. The version before stays live |
| A sync reports a `problem`, also with 200 | Look at `source`, and [what the problem means](neocloud-releases.md#tell-success-from-failure) |
| The app stopped with a changed setting or secret, also with 200 | Correct the value. [The change is kept](#settings-and-secrets) |

`status` succeeds when the server answers, also for an app that has failed. A script that needs a running app checks the `state`:

```sh
neocloud status shop | jq --exit-status '.state == "running"'
```

**After a broken connection or a 500, 502 or 504, look before you repeat a change**, because the server may have made it. Start with `history` and `status`, or `access` or `source` for a change of those.
[The API](neocloud-api.md#when-you-do-not-know-what-a-change-did) says what each of them can tell you.

## Deploy a folder or an archive

```sh
neocloud deploy shop ./shop
neocloud deploy shop shop.tar.gz
neocloud status shop
```

Use a folder that has only the files of the app, and keep credentials elsewhere. In an archive, `main.luau` and `neocloud.json` are at the top. Both have [the limits of any app](../requirements/NEOCLOUD.md#limits).

Review `neocloud.json` before the first deployment, which grants what it requests. A deployment by hand also pauses automatic updates from a release source.

## Settings and secrets

Values come from stdin, **byte for byte as UTF-8, including any newline at the end**. `printf '%s'` adds none, and `echo` adds one:

```sh
printf '%s' fast | neocloud setting shop MODE
printf '%s' "$SHOP_API_KEY" | neocloud secret shop API_KEY
neocloud secret shop API_KEY < api-key
neocloud access shop
neocloud unset shop MODE
```

- Take secrets from a secret manager, a protected variable of CI or a file that only you can read. This keeps them out of the history of the shell. A file often ends with a newline, which would become part of the secret.
- PowerShell adds a newline to text in a pipe to a program, so use a POSIX shell such as Git Bash for these commands.
- Each change is in effect when the command succeeds. It starts the app again, so `main.luau` runs again.
- **If the app stops with the new value, the command ends with 1 and the change stays.** Send a value that works, which starts the app again. A rollback keeps the current settings and secrets.

To replace a credential, follow [the order of steps](../requirements/NEOCLOUD.md#rotate-settings-and-secrets), and revoke the old one last.

## Deploy releases from CI

A release source ties an app to one repository and one file name. An operator sets it once:

```sh
neocloud source shop flying-dice/shop shop.tar.gz
```

Each time, this sets the whole source: without `--automatic`, updates wait for a promotion, and without `--pin`, all tags are taken. `--resume` ends a pause after a rollback or a deployment by hand.
Add `--automatic` only if you trust every release of this source, because eligible updates then go live without a review.

Run the CI job for protected tags only, and give it the token as a protected secret. It builds from exactly that tag, and sends the archive under the same name:

```sh
set -eu
git archive --format=tar.gz --output=shop.tar.gz "refs/tags/$TAG:shop"
sha256sum shop.tar.gz
neocloud sync shop flying-dice/shop shop.tar.gz "$TAG" shop.tar.gz > source.json
jq --arg tag "$TAG" '{is_live: (.live == $tag), live, candidate, paused}' source.json
```

- **The server trusts the repository and the tag that the job names**, because the job has the token. Protect the tags and the definition of the job as you protect the server.
- To release a commit without a tag, use its full hash in both places: `"$COMMIT:shop"` for `git archive`, and `"$COMMIT"` as `TAG`.
- Keep `shop.tar.gz` as an artifact, and send the same file when you repeat the job. An archive that is built again can have other bytes, and the server refuses these under a known tag.
- Exit 0 means that the sync went well. `live` is the tag that is live, and `candidate` the release that waits, with the reasons in `held_for`.

For a public release on GitHub, `neocloud sync shop` has the server fetch it instead.

### Approve exactly what you reviewed

The first release of a source waits for a promotion, and so does each later one without `--automatic` or with more access. Look at the candidate, and compare its `sha256` with that of the artifact that you reviewed:

```sh
neocloud source shop | jq .candidate
sha256sum shop.tar.gz
```

Then write the approval into `approval.json`, with the values that you reviewed:

```json
{
  "repository": "flying-dice/shop",
  "asset": "shop.tar.gz",
  "tag": "v1.1.0",
  "sha256": "SHA256",
  "grant": ["@neocloud/http"]
}
```

```sh
neocloud promote shop < approval.json
```

All five fields are required, and `grant` names everything in `requested_grants`. Together they identify one content from one source. If another candidate has arrived since, or the source has changed, the promotion is refused and the live version
goes on. **Write the approval from your review.** One that a script copies from the current candidate approves whatever waits at that moment.

To see what a candidate answers before you approve it, [preview it](neocloud-releases.md#4-preview-it) through the API.

## Roll back

```sh
neocloud history shop
neocloud rollback shop 3
neocloud status shop
```

The version keeps its number, and the app keeps its current data, grants, settings and secrets. A rollback pauses automatic updates. [Promote a candidate](#approve-exactly-what-you-reviewed) to go on, or resume, with all that the source should keep:

```sh
neocloud source shop flying-dice/shop shop.tar.gz --automatic --resume
neocloud sync shop
```

## Remove an app

```sh
neocloud --server https://neocloud.example.com status shop
neocloud --server https://neocloud.example.com remove shop --yes
```

Check the server and the name first, and name the server in the command. `--yes` confirms the removal, which deletes all versions, grants, settings, secrets and the release source. The app's SQL database and its KV values stay, and a new app with the same
name uses them again.
