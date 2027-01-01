# Choose the modules of an app by its manifest

**Status:** Proposed

## Context

The apps of the original NeoCloud have a `neocloud.json` and use `neocloud:http`. None of them uses Lute, but every app got `@lute` and `@sqlx` before this. Their
[port](../.journal/neocloud-apps.md) needs the original contract, and must not bring those packages along. Apps that are deployed already have no manifest, and must go on as they are.

## Decision

- **The manifest is the switch.** With one, an app gets the modules of `@neocloud` that it names: `http`, `json`, `sql`, `kv`, `env`, `log`, `url`, `uuid` and `unicode`. Without one, nothing changes for
  it. The manifest is kept with the files of each version, so a rollback brings back the rules of that version too.
- **`@neocloud/http` is the name of a module, and `neocloud:http` the only other way to write it.** Both are one entry in `manifest.rs`. `@neoc/json` and the like are no aliases, so a
  manifest that names them is refused.
- **A manifest that cannot be read, or that asks for more than there is, refuses the app.** It never falls back to the other kind of app, which would give it more than it asked for.
- **The two kinds share no list of modules.** `platform.rs` has its own files, aliases and Rust modules. The aliases of the other kind are reserved there, so that not even a file of the app can be behind them.
- **The Rust functions behind `@neocloud` are only for Luau files of NeoCloud.** `Files::offers_rust` decides that by the file that asks. An app cannot choose the name of its scripts, so it cannot pass for
  one of these. For the same reason, no function that loads source under a name is offered, not even to our own files.
- **The file that runs first is a module that returns itself as a function.** `require` lets no module wait, but this file can. `platform.rs` puts it into a function on its first line, so its lines and its name stay right.
- **JSON values stay in Rust, with a limit of their own.** The limit of a VM does not count them. When they reach theirs, Luau collects garbage once before that is an error.
- **The host knows which app calls, and no script says it.** `services.rs` and `database.rs` give each VM the name, settings, KV values and database of its app. So a script has no address, password or name of
  another app to give. `env` has only the `vars` of the manifest, and never the environment of the server.
- **Sharing takes both sides, and is only for `kv://apps/registry`.** Its owner, the app `apps`, shares it in `resources`, and the other app names it in `resource_allowlist`. The live manifest of the owner is
  asked each time, so a share that ends does so at once. An app can only put an entry under its own name.
- **An entry in the registry is held until its version is live.** Apps publish while they start, which is before the deployment is kept. Otherwise one that fails would replace the entry of the live version. The
  version before is ended first, so nothing late from it comes behind the new entry.
- **A deployment goes to the name in its URL or nowhere.** If `app` in the manifest is another one, it is refused. Leading a preview name to the app in the manifest would replace the live version.

## Alternatives

- **One list with permissions for each app** is less code, but then a mistake in a permission opens Lute or the database.
- **Tables in place of handles** need no limit of their own, but lose `null`, the difference between `{}` and `[]`, and digits of large numbers. The original apps also use the handles.

## Consequences

- A Luau directive such as `--!native` at the top of the file that runs first has no effect, because it is no longer at the top.
- What a version writes with SQL or KV while it starts stays, also if its deployment fails.
- With `neocloud dev`, only the app `apps` can use the registry, because no other app runs beside it.
- Apps that need Docker, a terminal (PTY) or another native package cannot be ported to this. Nor can those with `exports`, unless they drop them.
- A new API needs an entry in `manifest.rs`, its files and functions in `platform.rs`, a file in `luau/neocloud`, a limit of its own and tests of what is refused.
