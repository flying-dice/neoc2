# NeoCloud

Runs apps on a server, on `luau-vm`, the crate that `neoc` uses too. The spec is in [features](features/) with the tag `@neocloud`.

## Now

`neocloud dev FOLDER` [answers requests with one app](features/024-open-an-app-at-a-url.feature) at `http://127.0.0.1:8080/apps/NAME/`. `--listen ADDRESS` or `NEOCLOUD_LISTEN` changes the address.
An app is a Lute program that calls `serve` of `@lute/net/server`, so the same folder runs with `neoc`:

```lua
require("@lute/net/server").serve(function(request)
	return "<h1>Hello</h1>"
end)
```

The server owns the cores, [as OpenResty does](../decisions/2026-12-28-serve-apps-as-openresty-does.md): an app has one VM for each core, and each request is a task in one of them.

Built for the server to use: [a private PostgreSQL database for each app](features/023-keep-an-apps-data-private.feature), and
[queries from scripts](features/024-query-postgresql.feature), which work in plain `neoc` too.

## Next

- Deploy apps to a running server through an API with a token, and keep them in PostgreSQL ([#10](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/10))
