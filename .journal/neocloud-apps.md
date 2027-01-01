---
title: Porting the original NeoCloud apps
description: Historical plan for migrating earlier apps to NeoCloud.
editorial:
  status: internal
  kind: plan
  section: Historical material
  audience: Maintainers
  reviewer: luna
search: false
---

# Porting the original NeoCloud apps

Planning baseline at [NeoC2 9e3da948](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/tree/9e3da948). Keep the original app contract and use `@neocloud/*` for managed APIs. An app gets its own resources by default. Keep explicit sharing through resource URIs. No new binding file or named handle lookup. Every step has to work on a bare host, without Lute or Rust std, in both development and deployment.

NeoCloud offers no Docker, PTY or other host-control packages. The work is in [#72] to [#77], with isolation across all of them in [#78] and this plan in [!169]. It makes APIs available. It does not commit to porting all 20 apps.

## What the apps use

Static inventory of [neocloud-apps 54416b17](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/tree/54416b17/apps). Compared all 20 neocloud.json files, 28 runtime Luau files including local helpers, nine loom.config.luau files and [deployment tooling](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/scripts/deploy.mjs) with the [original sandbox](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/tree/858580f9/crates/neocloud/crates/sandbox/src/modules) and [current host](../crates/neocloud/src/sandbox.rs). Counts are apps with literal imports. They do not prove runtime behaviour or include transitive native dependencies. Browser packages such as @neocloud/shell stay in the frontend build.

All literal managed API, @neoc helper and resource imports match their manifests after normalizing the two spellings. External native imports are accounted for separately in Loom. Terminal also uses the Luau bit32 global for encoding.

**Zero direct Lute or Rust std imports.** All 20 use HTTP. The current host instead expects Lute serve and offers @sqlx. Removing those entry points alone would leave every app without its expected handler. Preserve [current isolation and deployment versions](../requirements/NEOCLOUD.md).

In the table HTTP is implicit. Managed names abbreviate both neocloud:name and @neocloud/name. Helpers abbreviate @neoc/name. Registry means kv://apps/registry. Desktop owns it as app id apps. Other registry users publish entries. Local helpers ship with the app.

| App source | Additional managed APIs and resources | Helpers | External native packages | Local imports |
| --- | --- | --- | --- | --- |
| [assistants](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/assistants/app/main.luau) | registry | json | — | — |
| [chats](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/chats/app/main.luau) | sql, kv, queue, registry, IPC | task, url, unicode, json | @bollard, @agent_client_protocol | json, tar, request, chat |
| [containers](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/containers/app/main.luau) | sql, registry | json, tracing | @bollard | ./image_reference, ./docker |
| [desktop](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/desktop/app/main.luau) | registry | — | — | — |
| [dns](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/dns/app/main.luau) | sql, env, registry | — | @dns | request |
| [keychain](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/keychain/app/main.luau) | sql, registry, exports | — | @keyring | — |
| [notebooks](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/notebooks/app/main.luau) | sql, registry | json, unicode | — | text |
| [notes](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/notes/app/main.luau) | sql, registry | json, unicode | — | — |
| [notes-react](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/notes-react/app/main.luau) | — | — | — | — |
| [notes-svelte](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/notes-svelte/app/main.luau) | — | — | — | — |
| [notes-vanilla](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/notes-vanilla/app/main.luau) | — | — | — | — |
| [notes-vue](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/notes-vue/app/main.luau) | — | — | — | — |
| [pages](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/pages/app/main.luau) | env, registry | json, tracing | @bollard | — |
| [processes](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/processes/app/main.luau) | registry | task | @sysinfo | — |
| [projects](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/projects/app/main.luau) | sql, registry | unicode | — | — |
| [pwadebug](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/pwadebug/app/main.luau) | sql, registry | json | — | — |
| [services](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/services/app/main.luau) | registry | — | @service_manager | — |
| [skills](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/skills/app/main.luau) | sql, registry, exports | json, unicode, yaml | — | — |
| [terminal](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/terminal/app/main.luau) | registry | — | @portable_pty | — |
| [todos](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/apps/todos/app/main.luau) | sql, registry, exports | unicode | — | — |

## Which apps this can unblock

**Twelve apps import no external native package.** They are candidates, each still to be tested. All of them also need the isolation of [#78]:

| Apps | Needs | Still open |
| --- | --- | --- |
| notes-vanilla, notes-react, notes-svelte, notes-vue | [#72], [#73] | — |
| desktop, assistants | [#72], [#73], [#75] | — |
| pwadebug | [#72] to [#75] | — |
| notes, notebooks, projects | [#72] to [#76] | — |
| todos | [#72] to [#76] | Its exports have no issue, and no caller in the inventory |
| skills | [#72] to [#76] | Its exports and YAML have no issue |

**Eight apps are blocked by seven external native packages.** NeoCloud loads no native modules from apps, and this plan neither grants these packages nor ports these apps:

| Blocked apps | Package |
| --- | --- |
| chats, containers, pages | @bollard |
| chats | @agent_client_protocol |
| dns | @dns |
| keychain | @keyring |
| processes | @sysinfo |
| services | @service_manager |
| terminal | @portable_pty |

The new APIs cover other imports of these eight, but do not unblock them. A Loom allow entry records an old dependency. It is never a grant.

## Contracts to recover

Counts in the first column are for all 20 apps, from the inventory.

| Existing use | Gap and proposed port | Acceptance evidence to collect |
| --- | --- | --- |
| Isolation of all apps with a manifest. [#78] | Today every app gets the same packages, including `@lute`, `@sqlx` and some of `@neoc` and `@rust`. Choose them for each app version instead: one with a manifest gets its own files and the `@neocloud/*` modules that it declares. See [Isolation](#isolation). | Run the same denial tests in `dev` and deployed for each of [#72] to [#77]. |
| Manifest and public files. [#72] | `AppFiles` in [app.rs](../crates/neocloud/src/app.rs) keeps only `.luau`, `.lua` and `.luaurc` files, so `neocloud.json` and `public/` are dropped without an error. Retain both in `dev`, `.tar.gz` ingestion, persisted versions and restore. Match `neocloud:name` and `@neocloud/name` in declarations and imports. Deny undeclared capabilities. Apps without a manifest keep what they have today during migration. | Use Notes Vanilla as the [original script stages it](#deployment). Serve public/index.html and assets under the app prefix in `dev`, after deployment, after a restart and after a rollback. Never serve the manifest or private sources. Test path and size limits. The current 2000 files and 8 MiB count only source files, so measure the builds first. |
| 20 HTTP handlers. [#73] | Implement `@neocloud/http` over host request handling. Keep on_request, response, method, app-relative path, header, param, length, text and json. Routing stays in the app. | In `dev` and deployed, check the demos' health and 404 routes, request methods, table replies, custom headers, invalid JSON, empty 204 and Notes 405. |
| 10 SQL clients. [#74] | Reuse the app-scoped PostgreSQL pool behind `@neocloud/sql`. Preserve query, exec, positional parameters and transactional batch with per-statement rows. No connection string in scripts. | Run Notes schema initialization repeatedly across workers, create, edit, trash and restore data. Check nested batch rows, rollback on failure, persistence on restart and redeploy, and cross-app denial. |
| 16 registry users, one direct KV client. [#75] | Restore URI resolution and registry put/list separately from private `@neocloud/kv` get, put and delete. Enforce both provider share and caller resource_allowlist. | Desktop lists one publisher's entry once after repeated publication and a restart. Test missing provider, revoked share and undeclared caller. The one direct KV client, Chats, is blocked, so a fixture app tests private keys and their isolation. |
| 2 environment readers. [#77] | `@neocloud/env` reads the non-secret vars that the app declares, and nothing of the host environment. Secrets stay with [#36]. | Both readers, DNS and Pages, are blocked. Use two fixture apps with different vars, an absent var and a variable of the host process. |
| Logging. [#77] | Route print and structured warnings to app-scoped host logs. `@neocloud/log` is only for the managed sink. Reading logs through the API stays in [#35]. | Attribute logs to app and version in dev and serve. Check separation and sensitive data handling. |
| 3 exporters, one IPC caller. No issue | Not planned. The one caller, Chats, is blocked and uses exports of Keychain and Skills only. Todos shares its three exports with `agents`, which is not in the inventory, and nothing there calls them. Skills and Todos still declare exports, so [#72] has to report them as unavailable instead of ignoring them. | Todos and Skills run their HTTP routes without IPC. |
| 1 queue consumer and producer. No issue | Not planned. Only Chats uses it. | — |

No direct imports of the original cache, cron or node modules. Defer these and unused sharing modes until a consumer or an independent requirement justifies them. [#42] also covers queues, scheduled work and looking at stored data. [#74] and [#75] alone do not close it, nor do [#72] and [#77] close [#35] or [#36].

## Isolation

[#78] applies from the first change of [#72], not after [#77]. Its rules are for apps with a manifest, and are the same in `dev` and deployed:

- **Modules:** no `@neoc`, `@rust`, `@lute`, `@std`, `@sqlx` or `@internal`, whether by import, by an alias in `.luaurc` or from a package that the app brings. The manifests that declare `@neoc/json` or `@neoc/unicode` move to `@neocloud/*` together with their imports. Declaring a raw module is an error, not a grant.
- **Host:** no filesystem, process, host environment or outgoing network. Errors do not show host paths, connection strings or the values of settings.
- **Private data:** no app reads another's rows, keys, logs, settings or files. The registry is the only sharing here, and needs both the provider's share and the caller's allowlist. Logs and error answers contain no customer data that the app did not write there itself. Tests use invented data.
- **Resources:** each new API has a limit and a test that exceeds it: public files, KV keys and values, registry entries, log volume, and the input and output of each helper. The present limits stay, such as 64 MiB of memory for each VM and 10 seconds for each request or SQL statement. One app at its limit does not stop another.

**[#78] does not remove support for apps without a manifest.** They keep the packages that they have today. An invalid manifest is refused, and never treated as a missing one. The rules follow the version, so a rollback also restores the rules of that version.

## Library decisions

JSON, URL, UUID and Unicode are part of the managed namespace, each as a narrow module. An explicit wrapper exposes only the listed functions of a vetted crate. The crate's own API, a general `@rust` namespace, network access and host control stay unavailable. Vet each crate for licence, maintenance, unsafe code and transitive dependencies, and bound the input that a wrapper accepts.

| Module | Surface | Crate to vet |
| --- | --- | --- |
| `@neocloud/json`. [#73] | Object and array constructors, null, get, set, push, length and to_table | `serde_json`, already in Cargo.lock |
| `@neocloud/url`. [#76] | Parsing into the fields that Chats checks | `url`, already in Cargo.lock |
| `@neocloud/uuid`. [#76] | Version 4 only | `uuid`, a new dependency |
| `@neocloud/unicode`. [#76] | fold, graphemes and grapheme_count | `unicode-segmentation`, already in Cargo.lock, for graphemes. Choose the crate for fold once the original results are recorded |

| Prior dependency | Apps | Proposed treatment |
| --- | ---: | --- |
| @neoc/json | 8 | Move to `@neocloud/json`. Preserve the value contract at HTTP, SQL and KV boundaries, including apps without this import. Test empty array vs object, null, and nested PostgreSQL documents returned directly to HTTP. Avoid a JSON string round trip. |
| @neoc/unicode | 6 | Move to `@neocloud/unicode`. Compare combining marks, emoji and search in Notes against original results. |
| @neoc/url | 1 | Move to `@neocloud/url`. Its only user, Chats, is blocked, so use its host, credentials, query, fragment and normalized href checks as fixtures. |
| None for UUID | 0 | No app in the inventory imports one. Test the version and variant bits and that values differ. |
| @neoc/tracing | 2 | Move warn(message, fields) to `@neocloud/log`. Both users, Containers and Pages, are blocked. Check existing print calls in Notes, Assistants and PWADebug. |
| @neoc/task | 2 | Not planned. Both users, Chats and Processes, are blocked. |
| @neoc/yaml | 1 | No managed module. Skills needs a YAML library among its own files, with decode_string and encode. Without one it stays unported. |
| App-local modules | 4 | Preserve sibling resolution. Among the candidates only Notebooks needs it, for text. Test name collisions with managed modules and app isolation. |

Any other utility ships with the app. Test actual module availability on the bare host. No general Lute or std fallback.

## Deployment

The staging of the original [scripts/deploy.mjs](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neocloud-apps/-/blob/54416b17/scripts/deploy.mjs) already fits this server, and stays:

1. Run the app's build.
2. Copy the contents of its `app` folder to the root of the stage. So `main.luau` and `neocloud.json` are at the root, where the host needs `main.luau`.
3. Copy `build/public`, if there is one, over `public/`. Fail if `public/index.html` is missing or empty.
4. Write the version and the `NAMESPACE` var into `neocloud.json`, and the version into `loom.config.luau`.

What follows has to change:

| Original behaviour | This server | Change |
| --- | --- | --- |
| Seals the stage as `.app.ntar` with the pinned `neoc` | Takes only `.tar.gz` | Pack the contents of the stage, with `main.luau` at the root of the archive. |
| Adds a native library for each module that Loom allows, outside the stage | Loads no native modules | Refuse the app before uploading, and name the module. The stage alone does not show that a library is missing. |
| Uploads to `dev~APP` by default, and to the bare app id for main, both on one host | No namespaces. [`Name::new`](../crates/neocloud/src/app.rs) refuses `~`, and the [API answers 400](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-api.html). The bare name on the same server would replace main and use its database | Map `dev` and `main` explicitly to separate servers with separate databases, and use the bare app id on each. Refuse `dev` before uploading if it has no server of its own. Never just drop the prefix. Namespaces are deferred in [#43]. |
| `NAMESPACE` tells the app where it runs | Does not select a target | Keep it as a declared var for the app's behaviour only. |
| Sends `grant_declared` and `label`, and reads `pending` and `skipped` | Ignores the first two, and never answers with the others | Do not rely on them. The host has to refuse what it cannot store or allow. |
| Expects a 16-character hexadecimal `revision` in the answer | Answers with a numeric `version` | Read `version`. |
| Waits until `index.html` has that revision in `x-neocloud-revision` | Sends no such header | Compare the returned `version` with the one that is `live` in `GET /api/apps/NAME/deployments`. Then check that `index.html` answers 200. |
| Accepts any answer below 500 from `/api/health`, since not every app has that route | The same is possible | Keep this for other apps. For the four demos, require 200 and their JSON. |

The tests use this staging for the demos, not a copy written for them. Move it into a function that both the script and the tests call, because `--seal-only` also downloads `neoc` and builds an `.app.ntar`. Staging needs no server or token.

`neocloud dev` names an app after its folder, so stage into a folder with the app id of the manifest. The script's temporary folders have a random suffix. The app id can differ from the source folder: Desktop is `apps`.

## Delivery sequence

1. **Capture fixtures before changing the host.** Record original HTTP, JSON, SQL, registry, URL, Unicode and denial cases against the pinned sources. Include neocloud.json app identity, entry, apis, resources, resource_allowlist, exports and vars.
2. **Retain manifests and public files, and isolate apps that have a manifest. [#72], [#78]** This comes before any upload of a staged app, because the server drops both today. Choose the modules by manifest here, so that no later API starts with the raw packages beside it. [#78] stays open through step 5: each API adds its denial and limit tests, in `dev` and deployed.
3. **Serve one shell demo end to end. [#73]** Implement `@neocloud/http` and `@neocloud/json`, then adapt what follows staging in [deployment](#deployment). Start with notes-vanilla, then React, Svelte and Vue. Validate `dev` and authenticated deployment with matching behaviour. Do not replace the original deploy path before parity.
4. **Add logs and settings. [#77]** These depend only on the manifest and can go in parallel with the next step.
5. **Prove CRUD, discovery and text handling. [#74], [#75], [#76]** Exercise Desktop with one publisher, then Notes as the SQL, JSON and Unicode reference. The other candidates can follow, each as its own decision. Use a disposable database and compare old and new response fixtures. Rehearse exporting data, importing into the new app scope, checking rows and rolling back before any live cutover.
6. **Remove compatibility only after consumers move.** This has no issue yet, and is not part of [#78]. Apps without a manifest keep `serve` of `@lute/net/server` and `@sqlx` until their owners have migrated. Check other deployments and rollback to older versions before retiring that path.

Each of [#72] to [#78] is accepted on a bare host: without the optional Lute bundle, neoc-lute or neoc-std, and with no host-control package. Check the host module list, build dependencies and staged packages as well as imports. Neither the eight blocked apps nor a run of all 20 is part of acceptance.

This is a source assessment. No apps have been ported or exercised against a live service in this review.

[#35]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/35
[#36]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/36
[#42]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/42
[#43]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/43
[#72]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/72
[#73]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/73
[#74]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/74
[#75]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/75
[#76]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/76
[#77]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/77
[#78]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/78
[!169]: https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/merge_requests/169
