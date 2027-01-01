---
title: Follow the releases of an app
description: Compare live and candidate versions, preview and promote a trusted release, or keep it on hold. Include CI uploads.
editorial:
  status: existing
  kind: procedure
  section: Running a NeoCloud server
  audience: Server operators
  reviewer: luna
---

# Follow the releases of an app

`neocloud serve` can install an app from the releases of a repository on GitHub, and update it from there. A release that arrives is the **candidate**. The live version answers all requests until the
candidate may take over and has started. The [scenarios](../requirements/features/043-follow-the-releases-of-an-app.feature) are the spec.

**Only promote releases from sources that you trust.** A live release can use everything that it was granted. With `@neocloud/sql` or `@neocloud/kv`, that includes reading, changing and deleting the data of the app,
and with `@neocloud/env` reading its [settings and secrets](neocloud-api.md#settings-and-secrets).

| Request | What it does |
| --- | --- |
| `GET /api/apps/NAME/source` | Shows the source, the live release, the candidate and the last problem |
| `POST /api/apps/NAME/source` | Sets the source, and how updates take over |
| `POST /api/apps/NAME/sync` | Fetches a public release from GitHub, or takes the archive that you send |
| `POST /api/apps/NAME/preview` | Lets the candidate answer one test request |
| `POST /api/apps/NAME/promote` | Makes the candidate live |

The examples use `api` from [Write a client for NeoCloud](neocloud-api.md#connect), which sends the token of the server, and this address:

```sh
shop="$NEOCLOUD_URL/api/apps/shop"
```

## Install an app

### 1. Set the source

```sh
api --json '{"repository":"flying-dice/shop","asset":"shop.tar.gz"}' "$shop/source"
```

`asset` is the exact name of a `.tar.gz` in each release, with `main.luau` and `neocloud.json` at its top. It has the same limits as [any deployment](../requirements/NEOCLOUD.md#limits).

Each `POST /source` sets everything, so send all that you want to keep:

| Field | If it is left out |
| --- | --- |
| `repository`, `asset` | The request is refused |
| `automatic`: whether eligible updates take over by themselves | `false` |
| `pinned`: the tag of the only release to take, or `null` | `null`, which follows the latest |
| `resume`: whether to end the pause after a rollback or a deployment by hand | `false`, and a pause stays |

This deploys nothing. A release that may take over with the new choice does so at the next sync.

### 2. Get a release

With an empty body and no query, the server fetches from public GitHub: the pinned release, or else the one that GitHub marks as the latest.

```sh
api --data '' "$shop/sync"
```

The server does this only when it is asked. To look for updates regularly, send this request from a schedule, or from CI after each release. To send the archive itself, see [Send a release from CI](#send-a-release-from-ci).

### 3. Inspect it

```sh
api "$shop/source"
```

```json
{
  "repository": "flying-dice/shop",
  "asset": "shop.tar.gz",
  "pinned": null,
  "automatic": false,
  "paused": false,
  "live": null,
  "candidate": {
    "tag": "v1.0.0",
    "sha256": "SHA256",
    "approved": false,
    "requested_grants": ["@neocloud/http"],
    "new_grants": ["@neocloud/http"],
    "held_for": ["new_source", "manual", "more_grants"]
  },
  "problem": null
}
```

`requested_grants` is all that the candidate asks for, and `new_grants` the part that the live version does not have or that [an operator has withdrawn](neocloud-api.md#review-and-change-grants). An app without a `neocloud.json` asks for `legacy`, which stands for
[all modules of such apps](../requirements/NEOCLOUD.md#apps-without-a-manifest).

To read its code, download the file of the release. It is the one that waits if its SHA-256 is that of the candidate:

```sh
curl --fail --location --remote-name https://github.com/flying-dice/shop/releases/download/v1.0.0/shop.tar.gz
sha256sum shop.tar.gz
tar -tzf shop.tar.gz
```

### 4. Preview it

```sh
api --json '{"path":"/"}' "$shop/preview"
```

The body takes the fields of [a test request](neocloud-api.md#send-a-test-request) except `version`. The answer has the `tag` and `sha256` of the candidate, and the `outcome`: `answered` with the `status`, `headers` and `body` from the app, or
`no_answer` with a `problem`. Users of the live app see nothing of it.

A preview runs the candidate in one VM of its own, which ends with it. It needs no grants, and gives none:

| What | In a preview |
| --- | --- |
| KV | Starts empty, and goes with the preview |
| SQL | Each call is an error |
| `@neocloud/env` | Only the `vars` of the manifest, without settings and secrets of the operator |
| Registry | The real one stays as it is |

So a preview shows pages and logic that work without data. A candidate that does not start here answers 422, and the reason is on the output of the server. One that needs SQL or a secret to start can fail here and still run once it is live.
To try it with data, use a second server with its own PostgreSQL.

### 5. Promote it

Name the `repository`, `asset`, `tag` and `sha256` that you have inspected, and in `grant` everything from `requested_grants`. All five are required, and without one it answers 400:

```sh
api --json '{"repository":"flying-dice/shop","asset":"shop.tar.gz","tag":"v1.0.0","sha256":"SHA256","grant":["@neocloud/http"]}' "$shop/promote"
```

`grant` must match `requested_grants` exactly, in any order. This holds for each promotion: the first one, one after a change of the source, and one that asks for nothing new. With something missing it answers 409, and with
something extra 422. If another candidate has arrived or the source has changed since you looked, it answers 409, also if the new source has the same archive under the same tag. The live version and its grants stay in each case.

A 200 means that the release is live. What you have granted is then added to [the grants of the app](neocloud-api.md#decide-what-an-app-may-use), where you can also withdraw it.

## Tell success from failure

Check two things after each sync:

1. **The status.** A refusal is `{"error":"..."}`, as in [the rest of the API](neocloud-api.md#refusals): 400 for a wrong request, 404 for an app without a source, 409 for a release that does not fit or a secret that cannot be read, and 422 for
   an archive that is no app.
2. **`problem`, also after a 200.** It is `null` if nothing went wrong. After a refusal, `GET /source` shows it. A release from another source, or other than the pinned one, is refused without a `problem`.

| `problem` | What happened | Status | What to do |
| --- | --- | --- | --- |
| `sync_failed` | The release could not be fetched | 200 | Check the release and its file, then sync again |
| `bad_archive` | The archive is no app that this server can run | 200 if it was fetched, 422 if it was sent | Correct the archive, then sync again |
| `tag_replaced` | A known tag came with other content | 409 | Publish it under a new tag |
| `did_not_start` | The release failed to start | 200 from a sync, 422 from a promotion | Publish a corrected release, or promote this one again |

The output of the server has the details. In each case the last working version stays live. A sync that fails also keeps the candidate that waits, and the server does not repeat it by itself. `live` names its release, or is `null` if it does not come from this source. Without a problem, `candidate` tells whether an update still waits. In a script:

```sh
api --data '' "$shop/sync" > source.json
jq --exit-status '.problem == null' source.json
jq '{live, waiting: .candidate.tag, held_for: .candidate.held_for}' source.json
```

**What `main.luau` writes with SQL or KV while it starts stays, also if the release then fails.** Changes to tables must suit the version before too.

## Choose how updates take over

With `"automatic":true`, a release takes over at the next sync if nothing holds it. Its code then runs with the access that the app has already, without a review. So use this only for a source whose every release you trust.

```sh
api --json '{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true}' "$shop/source"
```

`held_for` has each reason why a candidate waits. Promoting it settles all of them:

| Reason | Why it waits |
| --- | --- |
| `new_source` | No release of this source was promoted yet |
| `manual` | `automatic` is `false`, or [a pin dropped it](#pin-a-version) and another new release has arrived since |
| `more_grants` | It asks for more than the live version has, or for something that an operator has withdrawn |
| `rolled_back` | Updates are paused since a rollback or a deployment by hand |
| `tried_before` | It was live before, or did not start |

- **More access needs a promotion**, also with `automatic`, and also if `/access` grants it already. If a release gives up a module and a later one asks for it again, that one waits too.
- **A promotion approves one content from one source**, by its `repository`, `asset`, `tag` and `sha256`. It does not approve a later candidate. If the release does not start, it needs another promotion.
- **Releases count in the order in which they arrive**, not by the version in their tags. The last new one takes the place of the candidate that waits, so `v1.0.1` can follow `v1.1.0`. Send them in the order that you want, or pin one.
- A release that is announced again, also at the same time or after a restart, is deployed once. If a newer one has taken its place, it does not come back unless you pin it, so an old CI job can run again. One that [a pin has dropped](#pin-a-version) can.
- The server remembers the last 256 releases of the source, always with the live one and the last untried candidate that a pin has dropped. One from before them that is announced again counts as new.

### Promote updates yourself

Leave `automatic` out. Each update then waits, and you go through the same steps as for the first one:

```sh
api --json '{"repository":"flying-dice/shop","asset":"shop.tar.gz"}' "$shop/source"
api --data '' "$shop/sync"
api --json '{"path":"/"}' "$shop/preview"
api --json '{"repository":"flying-dice/shop","asset":"shop.tar.gz","tag":"v1.1.0","sha256":"SHA256","grant":["@neocloud/http"]}' "$shop/promote"
```

### Pin a version

```sh
api --json '{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"pinned":"v1.1.0"}' "$shop/source"
api --data '' "$shop/sync"
```

The sync fetches that release, and others are refused. It takes over under the same rules as any update, so a release that was live before waits for a promotion. To follow the latest again, send the source with `"pinned":null`.

A pin drops a candidate that is another release. If that one was never live and never failed to start, it can come back once you have removed the pin and it is synced again. It then follows the same rules as any update,
unless another new release has arrived under the pin: then it waits with `manual` for a promotion, even with `automatic`, so that the app does not go back to an older release by itself.

- It never takes the place of a pinned candidate that is still untried. Promote that one first.
- Once a new release arrives without a pin, the dropped one no longer comes back, unless you pin it.

### Change the source

Send `POST /source` with another `repository` or `asset`. The live version goes on, and the candidate of the old source is dropped. The first release of the new source waits for a promotion with its complete
`grant`, also if it asks for nothing new. The same holds for the first source of an app that you have deployed by hand: `new_grants` then has only what its live version does not have.

If you return to the source that the live version came from, `live` names its release again, and syncing that release deploys nothing. The next new release still waits with `new_source`.

To remove the source, delete the app with `DELETE /api/apps/NAME`. This answers 204 also if no release was ever live, and 404 if there is neither an app nor a source.

### Deploy by hand

`POST /api/apps/NAME/deployments` still [replaces the live version](neocloud-api.md#deploy) at once, without a promotion. So that no release replaces your version by itself, this also pauses updates, even with `automatic`: `paused` is `true`, and `live` is `null`
because the live version is no release. New releases wait with `rolled_back` until you [promote one or resume](#roll-back).

## Roll back

Find the version, and go back to it:

```sh
api "$shop/deployments"
api --json '{"version":1}' "$shop/rollback"
```

This pauses automatic updates: `paused` is `true`, and it stays so after a restart. Syncs still bring new candidates, which wait with `rolled_back`. The app keeps its current data, grants,
settings and secrets, so a version that needs a withdrawn grant answers 409. If the version is a release of the current source, `live` names it, also if the app had another source in between.

If the current source has since sent other content under the tag of that version, the rollback answers 409 with `the release came before with another content: nothing has changed`. The older version does not start, so it cannot change any data. The live version, the candidate and `paused` stay as they are.
To get the older content back, publish it under a new tag and promote that, or [deploy it by hand](#deploy-by-hand).

There are two ways to go on:

- **Promote a candidate.** This also ends the pause, so later updates are automatic again if `automatic` is `true`.
- **Resume**, which lets an eligible release take over at the next sync, without a promotion:

  ```sh
  api --json '{"repository":"flying-dice/shop","asset":"shop.tar.gz","automatic":true,"resume":true}' "$shop/source"
  api --data '' "$shop/sync"
  ```

The release that you left does not come back by itself, also after you resume. To return to it, roll back to its version, or pin and promote it.

## Send a release from CI

This works for private repositories and for servers that cannot reach GitHub. Name the whole source and the tag in the query, and send the archive as the body:

```sh
tar -czf shop.tar.gz -C shop .
api --data-binary @shop.tar.gz \
  --url-query "repository=flying-dice/shop" \
  --url-query "asset=shop.tar.gz" \
  --url-query "tag=$TAG" \
  "$shop/sync" > source.json
jq --exit-status '.problem == null' source.json
```

`--url-query` needs curl 7.87 or newer, and encodes a `+` in a tag as `%2B`, which the server needs. The repository and asset must be those of the source, and the tag the pinned one if there is a pin.

- **The repository and tag are a claim of the sender, which the server trusts** because of the token. It does not compare the archive with GitHub. With `automatic`, such a release can go live at once.
- The token of the server can do everything on it. Keep it as a protected secret of the CI, for jobs that only trusted people can change.
- Send the same file each time. An archive that is built again can have other bytes, and is then refused as `tag_replaced`.

## What the server needs for GitHub

- Direct HTTPS to `api.github.com`, `github.com`, `objects.githubusercontent.com` and `release-assets.githubusercontent.com`. It uses no proxy.
- Root certificates of the system. The [NeoCloud image](neocloud-image.md) has them.
- A public repository under its current name. The server sends no credentials to GitHub, so GitHub's limit for anonymous requests applies.

A fetch may take 2 minutes, and the archive may have 8 MiB. The server checks its size, and its SHA-256 if GitHub names one.
