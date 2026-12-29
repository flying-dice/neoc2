# sqlx-postgres, with a limit for the size of a message

`sqlx-postgres/` is the crate `sqlx-postgres` 0.9.1 of crates.io, with a small patch that `[patch.crates-io]` in [Cargo.toml](../Cargo.toml) puts in place of it. Its licences stay as they are.
The SHA-256 of the published `.crate` file is `b0e9e02f764a1fe640eeefc8eb33eeddd274204654ec9f2db8ff851a1dee2364`.

**Why:** PostgreSQL sends a value of up to 1 GB, and sqlx makes room for a whole message as soon as it has read its header, before any limit of ours counts it
([#13](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/13)). The patch adds `PgConnectOptions::max_message_size`, off by default, and the error `PgMessageTooLarge`.
Without the patch, `sqlx-module` does not compile, so the limit cannot get lost without notice.

**See the patch:**

```sh
folder=$(mktemp -d)
curl -fsSL https://static.crates.io/crates/sqlx-postgres/sqlx-postgres-0.9.1.crate -o "$folder/crate"
sha256sum "$folder/crate"
tar -xzf "$folder/crate" -C "$folder"
diff -ru "$folder/sqlx-postgres-0.9.1" vendor/sqlx-postgres
```

**Upgrade:** `sqlx` is pinned to `=0.9.1` in our crates, so it does not move alone. Save the patch with the commands above, put the source of the new version here, apply the patch, and change the
pins, the version and the checksum. Check that every read from the socket still passes the check in `recv_unchecked` (`src/connection/stream.rs`), and run the tests of `sqlx-module` and `neocloud`.

**Remove it** once sqlx has such a limit itself.
