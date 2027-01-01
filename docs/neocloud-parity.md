---
title: From the NeoCloud before this one
description: Map old operations to supported ones and identify what needs redeploying.
editorial:
  status: existing
  kind: procedure
  section: Running a NeoCloud server
  audience: Server operators
  reviewer: luna
---

# From the NeoCloud before this one

What operators could do with [the original NeoCloud](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/tree/858580f9/crates/neocloud), and where it is now. Compared on 2026-12-29 by reading
its [routes](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/858580f9/crates/neocloud/crates/api/src/router.rs),
[operator CLI](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/858580f9/crates/neocloud/src/cli.rs),
[MCP tools](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/858580f9/crates/neocloud/crates/api/src/mcp.rs) and
[console pages](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/tree/858580f9/crates/neocloud/console/src/lib/pages), not by running it. The API of today is in
[Write a client for NeoCloud](neocloud-api.md).

## What has changed in the operations that are there

Scripts for the original API need these changes:

| Operation | Before | Now |
| --- | --- | --- |
| All | The token was optional | The server does not start without one |
| All | Apps could be in a namespace, as `NAMESPACE~APP` | No namespaces: such a name answers 400 |
| `GET /api/apps` | `{"apps":{"shop":"REVISION"}}` | `{"apps":[{"name":"shop","path":"/apps/shop/","state":"running","version":3}]}` |
| `POST .../deployments`, body | JSON with the files, `.zip`, `.tar.gz`, a bundle or `.app.ntar` | Only `.tar.gz`, whatever `Content-Type` says |
| `POST .../deployments`, query | `label`, `grant`, `grant_declared`, `granted_by`, `format` | Ignored. [`POST .../access`](neocloud-api.md#decide-what-an-app-may-use) changes grants |
| `POST .../deployments`, answer | `app`, `revision`, `label`, `preview`, `granted`, `pending`, `artifact_digest`, `skipped` | `name`, `path`, `state`, `version` |
| `POST .../deployments`, an app that is refused | 400, or 422 for JSON that cannot be read | 422, or 409 if an update needs a grant |
| `GET .../deployments` | `{"revisions":[...]}` with `id`, `label`, `created_at` in seconds, `active`, `release`, `held`, `artifact` | `{"deployments":[...]}` with `version`, `live`, `deployed_at` and `live_at` as text |
| `GET .../deployments`, unknown app | 200 with an empty list | 404 |
| `POST .../rollback`, body | `{"revision":"ID","accept":true,"by":"cli"}` | `{"version":3}`. A body with `revision` answers 400 |
| `POST .../rollback`, answer | `app`, `revision`, `held`, `extra`. It could be 200 without a rollback, if `held` | `name`, `path`, `state`, `version`. 200 always means that the version is live, and 409 that it needs a grant |
| `DELETE /api/apps/NAME` | 200 with `app`, `deleted`, `unbound`. 409 if other apps used it, unless `force=true` | 204 without a body. `force` is ignored |
| `DELETE /api/apps/NAME`, data | Deleted with the app | The database and the KV values of the app stay. Its grants, settings and secrets are deleted. The desktop no longer lists it |

A **revision** was named by a digest of its content, and all were kept. A **version** is a number for each app, and [the last 20 that were live](../requirements/features/029-release-and-roll-back-an-app.feature)
are kept. Nothing turns one into the other, and this server does not read the database of the original one. Deploy the apps again.

## What has changed for apps

An app keeps its `neocloud.json`, its `public/` and its handler for `neocloud:http`, if it [names nothing that this server has not](../requirements/features/034-give-an-app-only-what-it-names.feature).
[NeoCloud](../requirements/NEOCLOUD.md#apps-with-a-manifest) has the modules with their limits, and [the plan for the apps](neocloud-apps.md) is from before they were made. This compares the source of both, and no original app has been run here.

| Before | Now |
| --- | --- |
| `neocloud:http` or `@neocloud/http`, and so for each module | Both still work. `@neocloud/http` is the one to write |
| `@neoc/json`, `@neoc/url`, `@neoc/unicode` | `@neocloud/json`, `@neocloud/url`, `@neocloud/unicode`, in `apis` and in the script |
| `warn` of `@neoc/tracing` | `warn` of `@neocloud/log` |
| `neocloud:sql` | [The same calls](../requirements/features/035-use-neocloud-resources.feature), without `bind` |
| `neocloud:kv` | `get`, `put` and `delete`. No `list`, `ttl` or `bind` |
| `neocloud:env`, for variables and secrets | Both work. [Settings and secrets of the operator](neocloud-api.md#settings-and-secrets) come before the `vars` of the manifest. Keep secrets out of `vars` |
| `resource_allowlist` and `share`, for KV, SQL, queues and IPC | Only `kv://apps/registry`, written exactly so. It has `put`, for the app's own name, and `list` with `limit` |
| `neocloud:queue`, `neocloud:cron`, `neocloud:cache`, `neocloud:node` | Refused |
| `exports`, and other fields that ask for something | Refused, unless they are empty |
| `@neoc/task`, `@neoc/yaml` | Refused. An app can bring Luau files of its own |
| Native packages, such as those for Docker or terminals (PTY) | Refused. Nothing replaces them |

In detail:

- The app name in the manifest must be the one in the URL, because there are no namespaces. `dev~shop` answers 400, and `shop-preview` with the manifest of `shop` answers 422.
  **Do not drop the prefix to get a preview deployed: that replaces the live `shop`.** Use a second server with its own PostgreSQL, or [preview a release](neocloud-releases.md#4-preview-it), which runs without the app's data.
- An entry that an app puts into the registry while it starts is only there once its version is live.
- `request.path` is as it was sent, so `%20` stays. `request.node` is gone.
- An app finds its own files by their paths, as in `require("./lib/text")`. `require("lib.text")` is an error.
- A table for JSON must be a list without gaps or have only texts as names. The original one could leave out what did not fit.
- [`to_table()` gives `json.null` for a `null`](../requirements/NEOCLOUD.md#apps-with-a-manifest), which counts as true in a condition, and an integer that Luau has not exactly is an error.
- A failed request answers 500 with a fixed text. The reason is on the output of the server.

An app without a `neocloud.json` is a program that calls `serve` of `@lute/net/server`. The server uses only its `.luau`, `.lua` and `.luaurc` files, and its `public/` does nothing.

## Where each workflow is

**Here** works now. **Not here** does not. An issue behind it is about the subject, and no promise. A path of the API that the server does not have answers
[`unsupported`](neocloud-api.md#what-a-server-can-do). The columns Console, CLI and MCP name what the original had.

| Workflow | Console | CLI | MCP | Now |
| --- | --- | --- | --- | --- |
| List the apps, with the live version | Projects | `apps` | `list_apps` | **Here:** `GET /api/apps` |
| Deploy a folder | Deployments | `deploy` | `deploy_app` | **Here:** `POST /api/apps/NAME/deployments` |
| List what was deployed | Deployments | | `list_revisions` | **Here:** `GET /api/apps/NAME/deployments` |
| Go back | Deployments | `rollback` | `rollback_app` | **Here:** `POST /api/apps/NAME/rollback` |
| Remove an app | Overview | `apps rm` | `delete_app` | **Here:** `DELETE /api/apps/NAME` |
| Run one folder while working on it | | `dev` | | **Here:** `neocloud dev FOLDER`, which [loads it again on each save](../requirements/features/038-see-each-change-of-an-app-at-once.feature) |
| Details of an app | Projects, Overview | `apps` | `list_projects` | **Here:** `GET /api/apps/NAME`, one app for each request. `GET /api/apps` lists them |
| Health, limits and what the server offers | Shell | | `platform_info` | **Here:** `GET /api/health` and `GET /api/capabilities` |
| See the files of a version | Code | | `get_revision` | **Here:** `GET /api/apps/NAME/deployments/VERSION` lists their paths and sizes, and the same path with `/code` gives [the Luau source](neocloud-api.md#find-out-what-is-wrong). The contents of other files stay on the server |
| Send a test request, also to a version that is not live | Overview | | `invoke_app` | **Here:** `POST /api/apps/NAME/invoke`. A version that is not live [runs in isolation](neocloud-api.md#send-a-test-request), with empty keys and values and without a database. For a live version with settings or secrets from the operator, the answer has [the outcome and the status](neocloud-api.md#where-values-are-hidden) |
| Read logs | Logs | `logs` | `read_logs` | **Here:** `GET /api/apps/NAME/logs` explains [what happened, when and why](neocloud-api.md#logs), with the source line when available. It keeps the latest entries until the server restarts. The app's own texts are on the output of the server, where warnings of `@neocloud/log` name their app and version |
| Review, grant and withdraw what an app may use | Environment | `deploy --grant`, `rollback --accept` | `list_grants`, `set_grants`, `grant_module`, `revoke_module`, `grant_history` | **Here:** `GET` and `POST /api/apps/NAME/access` [review and change the current grants](neocloud-api.md#review-and-change-grants) of one app. The first deployment grants what it requests, and an update that requests more waits for a grant |
| Settings and secrets | Environment | `secret set`, `list`, `delete` | `list_secrets`, `set_secret`, `delete_secret` | **Here:** `POST /api/apps/NAME/access` [sets, rotates and removes them](neocloud-api.md#settings-and-secrets), and `GET` lists their names. Secrets are encrypted with [`NEOCLOUD_SECRET_KEY`](../requirements/NEOCLOUD.md#keep-secrets) |
| Start an app from a template | Projects | `init` | `init_app` | **Here** on a computer: [`neocloud init`](command-line.md#start-a-project), with one template. **Not here** on the server |
| Install from releases, preview, hold and accept updates, webhooks | Releases | `install` | `add_source`, `remove_source`, `catalog_app`, `sync_releases`, `deploy_release`, `accept_release` | **Here:** [`source`, `sync`, `preview` and `promote`](neocloud-releases.md) of `/api/apps/NAME/`. CI or a schedule calls `sync` with the token, in place of a webhook. A source can be changed, but not removed alone |
| Deploy a sealed `.app.ntar` | | `deploy` | | **Not here:** pack the files of the app [as a `.tar.gz`](neocloud-api.md#deploy) |
| Look at KV and SQL of an app from outside | Kv, Sql | | `kv_list`, `kv_delete`, `sql` | **Not here:** [#42]. Apps themselves have both |
| Queues, dead letters and scheduled jobs | Queues | | `send_queue_message`, `queue_status`, `redrive_dead_letters` | **Not here:** [#42] |
| Nodes of a cluster, namespaces and hosts of their own | Cluster | `--namespace` | `cluster_status` | **Not here:** [#43] |
| Telemetry adapters | Adapters | | `list_adapters`, `install_adapter`, `set_adapter_active`, `remove_adapter` | **Not here:** [#43] |

An assistant can use MCP again, with [`neocloud mcp`](neocloud-mcp.md). It is a program that the assistant starts and talks to on stdin and stdout, and it calls the API with the operator's token.
The server itself has no `/mcp`, so a client that is set up with that URL has to change. Of the original tools, `neocloud mcp` has only `platform_info`, `list_apps`, `list_revisions`, `get_revision`, `read_logs`,
`deploy_app` and `rollback_app`, and the new `get_app`. Their arguments and answers are those in its guide, not the original ones.

Operators have a command line again too, in `neocloud` itself: [Operate NeoCloud from the command line](neocloud-cli.md). Scripts for the original one need changes:

| Before | Now |
| --- | --- |
| `apps` | `list`, and `status NAME` for one app |
| `apps rm` | `remove NAME --yes` |
| `deploy` | `deploy NAME FOLDER_OR_TGZ`, without `--grant` |
| `rollback` | `rollback NAME VERSION`, without `--accept`. `history NAME` lists the versions |
| `logs` | `logs NAME` |
| `secret set`, `list` and `delete` | `secret NAME KEY` with the value on stdin, `access NAME` and `unset NAME KEY`. `setting NAME KEY` is for values that are not secret |
| `install` | `source`, `sync` and `promote` |

`access` shows grants. The first `deploy` of an app grants what it requests, and `promote` what its approval names. Any other change of grants needs the console or the API. Previews of a release, test requests, the files of a version and health have no command, and are in both too. Capabilities are only in the API and `neocloud mcp`.

Operators have a console again too ([#38]), which the server has at `/console/`: [Use the NeoCloud console](neocloud-console.md). Its files are in `neocloud` itself, so it works offline. It asks for the operator's token, and keeps it only in memory, until the page is reloaded.
It can list, deploy, inspect, roll back and remove apps, show their Luau source and logs, send test requests, change grants, settings and secrets, and follow releases. It has no pages for what is not here.

[#38]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/38
[#42]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/42
[#43]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/43
