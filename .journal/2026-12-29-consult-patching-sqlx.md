# 2026-12-29: how others limit one message, and carry a patch

**Asked:** the six consultants: sqlx makes room for a whole message of PostgreSQL, up to 1 GB. We keep a copy of `sqlx-postgres` with a patch that refuses
a message over a limit before that, and closes the connection.

**Take**
- Go: pgx has [the same option](https://github.com/jackc/pgx/blob/v5.14.1/pgconn/config.go). It looks at the length before it reads the rest, and closes the connection.
- All with a limit for WebSockets close and do not read on for later use, such as
  [uWebSockets in Lute](https://github.com/luau-lang/lute/blob/b1d3dca/lute/net/src/server.cpp#L39), with 16 MiB as well.
- Bun and Python: keep the checksum of the original, and a way to see our change alone. Lute: write down when the patch goes.
- Five of six: Cargo [only warns](https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html) if a patch is not used. Ours fails to compile then, because `sqlx-module` calls the new option.

**Leave**
- Node.js: a limit for every connection. Scripts of plain `neoc` have no other limits either, and the server of an app sets one.
- Lute, Bun and Python: the original with a patch file, applied by a script. Cargo has no step for that, so the copy has the patch in it.
- Four of six: offer it to sqlx now. That is public, so the owner decides.

**All six warned** that a limit for one message is none for an app: connections and rows multiply it. So the feature says what they add up to. Drivers for
PostgreSQL without any limit are common: node-postgres, Bun's, deno-postgres and asyncpg.
