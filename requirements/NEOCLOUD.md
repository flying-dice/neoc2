# NeoCloud

Placeholder. It will describe how neoc runs many apps on a server. The server will be a program of its own on `luau-vm`, the crate that the command
line uses too. `luau-vm` can already [limit the time and memory of a script](features/018-keep-a-script-within-limits.feature).

Built so far, for the server to use: [a private PostgreSQL database for each app](features/023-keep-an-apps-data-private.feature), and
[queries from scripts](features/024-query-postgresql.feature), which work in plain `neoc` too.
