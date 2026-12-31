# Porting the original NeoCloud apps

Planning baseline at [NeoC2 9e3da948](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/tree/9e3da948). Keep the original app contract and use `@neocloud/*` for managed APIs. An app gets its own resources by default. Keep explicit sharing through resource URIs. No new binding file or named handle lookup. Neither development nor deployment should require installing Lute or Rust std.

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

## Contracts to recover

| Existing use | Gap and proposed port | Acceptance evidence to collect |
| --- | --- | --- |
| 20 HTTP handlers | Implement `@neocloud/http` over host request handling. Keep on_request, response, method, app-relative path, header, param, length, text and json. Routing stays in the app. | Serve public/index.html and assets under the app prefix. Check the demos' health and 404 routes, table replies, custom headers, invalid JSON, empty 204 and Notes 405. Never serve private files. |
| 10 SQL clients | Reuse the app-scoped PostgreSQL pool behind `@neocloud/sql`. Preserve query, exec, positional parameters and transactional batch with per-statement rows. No connection string in scripts. | Run Notes schema initialization repeatedly across workers, create, edit, trash and restore data. Check nested batch rows, rollback on failure, persistence on redeploy and cross-app denial. |
| 16 registry users, one direct KV client | Restore URI resolution and registry put/list separately from Chats' private `@neocloud/kv` get, put and delete. Enforce both provider share and caller resource_allowlist. | Desktop lists the 15 publishers without duplicates after restart. Test missing provider, revoked share, undeclared caller and private picture isolation. |
| 3 exporters, one IPC caller | Keep returned export tables and ipc:// URIs. Chats calls keychain/secrets_get, keychain/secrets_list, skills/skills_list and skills/skill_files. Todos also exports to agents, absent from this snapshot. | Test with fixture providers first. Check caller identity, export share, missing exports, revocation and JSON results. Keep grants per export. |
| 1 queue consumer and producer | Restore `@neocloud/queue` send and on_message for Chats' turns queue, including message:body(). | Test delivery after restart, duplicate handling, failure and recovery. Verify what the handler reports when Chat.run fails inside pcall before relying on retries. |
| 2 environment readers | DNS and Pages read only NAMESPACE via `@neocloud/env`. Retain deploy-supplied manifest vars. | Verify main and preview settings differ and process environment stays inaccessible. |
| Logging | Route print and structured warnings to app-scoped host logs. Proposed `@neocloud/log` only for the managed sink. | Attribute logs to app and version in dev and serve. Check separation and sensitive data handling. |

No direct imports of the original cache, cron or node modules. Defer these and unused sharing modes until a consumer or an independent requirement justifies them. [#42](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/42) also covers scheduled work. App parity alone does not close it.

## Library decisions

| Prior dependency | Apps | Proposed treatment |
| --- | ---: | --- |
| @neoc/json | 8 | Preserve the value contract at HTTP, SQL, KV, IPC and queue boundaries, including apps without this import. Supply object and array constructors through a separate compatible library. Test get, set, push, length, to_table, null, empty array vs object, and nested PostgreSQL documents returned directly to HTTP. Avoid a JSON string round trip. |
| @neoc/unicode | 6 | Package grapheme_count, graphemes and fold independently. Compare combining marks, emoji and search against original results before substituting implementations. |
| @neoc/tracing | 2 | Port warn(message, fields) to managed logging. Check existing print calls in Notes, Assistants and PWADebug too. |
| @neoc/task | 2 | Chats and Processes need yielding waits. Check whether integration completion or sampling can replace polling. Otherwise provide a narrow scheduler adapter and test cancellation without blocking a worker. |
| @neoc/url | 1 | Keep URL parsing in a library. Exercise Chats' host, credentials, query, fragment and normalized href checks. |
| @neoc/yaml | 1 | Package Skills' decode_string and encode independently. Verify front matter round trips and malformed input. |
| App-local modules | 4 | Preserve sibling resolution for chat, json, request, tar, text and relative Docker helpers. Chats' local json encoder is distinct from @neoc/json. Test name collisions and app isolation. |

Keep utilities out of the managed namespace. Test actual package availability on the bare host. Check built-in os.time in Processes and bit32 in Terminal separately from package imports. No general Lute or std fallback.

Eight apps need seven external native integrations. Preserve each as a separate port decision. Containers, Pages and Chats use Bollard. Chats also uses Agent Client Protocol. DNS serves zones, Keychain uses a credential store, Processes samples sysinfo, Services manages services and Terminal opens PTYs. Check version, ABI, deployment policy and permissions for each. Use isolated fixtures or a separately authorized service where the host cannot offer that access. A Loom allow entry records an old dependency, never an automatic platform grant. Keep these out of the default CRUD host.

## Delivery sequence

1. **Capture fixtures before changing the host.** Record original HTTP, JSON, SQL, registry and denial cases against the pinned sources. Preserve neocloud.json app identity, entry, apis, resources, resource_allowlist, exports and vars. Normalize both spellings for comparison and migrate imports and declarations together. Deny undeclared capabilities. Keep native package policy separate.
2. **Deploy one shell demo end to end.** Start with notes-vanilla, then React, Svelte and Vue. Adapt the staging step to send the [current tar.gz format](neocloud-parity.md) instead of .app.ntar. Keep the public build, local files, manifest and namespace injection. Validate both dev and authenticated deployment with matching behaviour. Do not silently discard native requirements or replace the original deploy path before parity.
3. **Prove discovery and CRUD.** Bring up desktop, Assistants and PWADebug, then Notes as the SQL, JSON and Unicode reference. Port Projects and Notebooks next. Use a disposable database and compare old and new response fixtures. Rehearse exporting data, importing into the new app scope, checking rows and rolling back before any live cutover.
4. **Prove sharing and background work.** Port Todos and Skills including their exports. Test Chats with fixture IPC providers and a real managed queue. Verify all negative cases before connecting Keychain. Track the external integrations in parallel, starting with the single-provider apps. Complete Chats last with real authorized providers.
5. **Remove compatibility only after consumers move.** Run all 20 apps in dev and deployed modes, including the desktop launch flow. Run in a clean environment without the optional Lute bundle, neoc-lute or neoc-std. Check the host module list, build dependencies and staged packages as well as imports. Verify old Lute, Rust std, raw SQLx and internal host entry points are unavailable to apps. Retire the old path only after checking other deployments and rollback.

This is a source assessment. No apps have been ported or exercised against a live service in this review.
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
