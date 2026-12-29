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
| `POST .../deployments`, query | `label`, `grant`, `grant_declared`, `granted_by`, `format` | Ignored |
| `POST .../deployments`, answer | `app`, `revision`, `label`, `preview`, `granted`, `pending`, `artifact_digest`, `skipped` | `name`, `path`, `state`, `version` |
| `POST .../deployments`, an app that is refused | 400, or 422 for JSON that cannot be read | 422 |
| `GET .../deployments` | `{"revisions":[...]}` with `id`, `label`, `created_at` in seconds, `active`, `release`, `held`, `artifact` | `{"deployments":[...]}` with `version`, `live`, `deployed_at` and `live_at` as text |
| `GET .../deployments`, unknown app | 200 with an empty list | 404 |
| `POST .../rollback`, body | `{"revision":"ID","accept":true,"by":"cli"}` | `{"version":3}`. A body with `revision` answers 400 |
| `POST .../rollback`, answer | `app`, `revision`, `held`, `extra`. It could be 200 without a rollback, if `held` | `name`, `path`, `state`, `version`. 200 always means that the version is live |
| `DELETE /api/apps/NAME` | 200 with `app`, `deleted`, `unbound`. 409 if other apps used it, unless `force=true` | 204 without a body. `force` is ignored |
| `DELETE /api/apps/NAME`, data | Deleted with the app | The database of the app stays |

A **revision** was named by a digest of its content, and all were kept. A **version** is a number for each app, and [the last 20 that were live](../requirements/features/029-release-and-roll-back-an-app.feature)
are kept. Nothing turns one into the other, and this server does not read the database of the original one. Deploy the apps again.

An app also changes: it calls `serve` of `@lute/net/server`. The server uses only its `.luau`, `.lua` and `.luaurc` files, so `public/` and `neocloud.json` do nothing.

## Where each workflow is

**Here** works now. **Planned** has a story in M3. **Deferred** has one outside of M3. Until then, the server answers that the operation is
[`unsupported`](neocloud-api.md#what-a-server-can-do).

| Workflow | Console | CLI | MCP | Now |
| --- | --- | --- | --- | --- |
| List the apps, with the live version | Projects | `apps` | `list_apps` | **Here:** `GET /api/apps` |
| Deploy a folder | Deployments | `deploy` | `deploy_app` | **Here:** `POST /api/apps/NAME/deployments` |
| List what was deployed | Deployments | | `list_revisions` | **Here:** `GET /api/apps/NAME/deployments` |
| Go back | Deployments | `rollback` | `rollback_app` | **Here:** `POST /api/apps/NAME/rollback` |
| Remove an app | Overview | `apps rm` | `delete_app` | **Here:** `DELETE /api/apps/NAME` |
| Run one folder while working on it | | `dev` | | **Here:** `neocloud dev FOLDER`. Several folders, and loading again on each save: planned, [#19] |
| Details of the apps in one answer | Projects, Overview | `apps` | `list_projects` | Planned: [#35] |
| Health, limits and what the server offers | Shell | | `platform_info` | Planned: [#35] |
| See the files of a version | Code | | `get_revision` | Planned: [#35] |
| Send a test request, also to a version that is not live | Overview | | `invoke_app` | Planned: [#35] |
| Read logs | Logs | `logs` | `read_logs` | Planned: [#35]. Until then, on the output of the server |
| Review, grant and withdraw what an app may use | Environment | `deploy --grant`, `rollback --accept` | `list_grants`, `set_grants`, `grant_module`, `revoke_module`, `grant_history` | Planned: [#36] |
| Settings and secrets | Environment | `secret set`, `list`, `delete` | `list_secrets`, `set_secret`, `delete_secret` | Planned: [#36] |
| Start an app from a template | Projects | `init` | `init_app` | Planned: [#37] on the server, [#15] and [#20] on a computer |
| Install from releases, preview, hold and accept updates, webhooks | Releases | `install` | `add_source`, `remove_source`, `catalog_app`, `sync_releases`, `deploy_release`, `accept_release` | Planned: [#37] |
| Deploy a sealed `.app.ntar` | | `deploy` | | Planned: [#17] for the packages, [#37] for installing them |
| Look at KV and SQL | Kv, Sql | | `kv_list`, `kv_delete`, `sql` | Deferred: [#42] |
| Queues, dead letters and scheduled jobs | Queues | | `send_queue_message`, `queue_status`, `redrive_dead_letters` | Deferred: [#42] |
| Nodes of a cluster, namespaces and hosts of their own | Cluster | `--namespace` | `cluster_status` | Deferred: [#43] |
| Telemetry adapters | Adapters | | `list_adapters`, `install_adapter`, `set_adapter_active`, `remove_adapter` | Deferred: [#43] |

The clients themselves are planned too: the CLI in [#20], the console in [#38] and MCP in [#39]. This server has no `/console/` and no `/mcp`.

[#15]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/15
[#17]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/17
[#19]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/19
[#20]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/20
[#35]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/35
[#36]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/36
[#37]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/37
[#38]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/38
[#39]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/39
[#42]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/42
[#43]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/43
