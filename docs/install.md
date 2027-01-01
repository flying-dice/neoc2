---
title: Install NeoC2
description: Install neoc on Windows x64, or both neoc and neocloud on Linux x64, Linux ARM64 and Apple silicon Macs.
editorial:
  status: existing
  kind: procedure
  section: Getting started
  audience: New users
  reviewer: luna
---

# Install NeoC2

Download [a release](https://github.com/flying-dice/neoc2/releases) or use the scripts below. You need no Rust toolchain. The scripts check each file against the SHA256SUMS of the same release and check its version before replacing a program. The checksums detect damaged downloads. They come from the same publisher as the binaries.

| Platform | Asset suffix | Programs |
| --- | --- | --- |
| Linux x64 with glibc 2.36+ and libstdc++ | `x86_64-unknown-linux-gnu` | neoc, neocloud |
| Linux ARM64 with glibc 2.36+ and libstdc++ | `aarch64-unknown-linux-gnu` | neoc, neocloud |
| Apple silicon | `aarch64-apple-darwin` | neoc, neocloud |
| Windows x64 | `x86_64-pc-windows-msvc.exe` | neoc |

## Bash on Linux or macOS

Choose one command. The first installs only the bare CLI, the second only the server, and the third both.

```sh
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash)
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash -s -- neocloud)
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash -s -- neoc neocloud)
```

Add `$HOME/.neoc/bin` to PATH in your shell profile. To check the CLI now, run `"$HOME/.neoc/bin/neoc" --version`. For the server use `"$HOME/.neoc/bin/neocloud" --help`.

## PowerShell on Windows x64

```powershell
irm https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.ps1 | iex
& "$HOME\.neoc\bin\neoc.exe" --version
```

Add `%USERPROFILE%\.neoc\bin` to the user PATH to run `neoc` by name. Close running copies before upgrading.

## Upgrade or roll back

The default directory is shared with the legacy installer. If you still use that runtime, set `NEOC_INSTALL_DIR` to a separate directory before installing. Set `NEOC_VERSION` to an exact tag such as `v0.0.2` to select a release, or leave it unset for the latest stable release. A release candidate is installed only by its exact tag, once it is on the [releases page](https://github.com/flying-dice/neoc2/releases). To use an offline copy, set both `NEOC_VERSION` and `NEOC_RELEASE_DIR`, the directory containing trusted assets and their SHA256SUMS.

Review the [CLI changes](command-line.md) before switching existing projects. Rust std and Lute are separate packages.

### Upgrade the programs

If you run a server, follow [Upgrade a server](#upgrade-a-server) instead.

1. Commit or copy your projects. The installer leaves projects, packages and configuration alone.
2. Record the output of `neoc --version`, and copy the installed programs to another directory. The installer keeps no previous copy.
3. Close running copies, and run the installer again with the same `NEOC_INSTALL_DIR`. On Linux and macOS, name each program that you use.
4. Check `neoc --version`, then run a script of your own.

To check the new version apart from your projects, start in an empty directory:

```sh
neoc init hello
neoc hello/main.luau
```

It prints `Hello from neoc`. With NeoCloud, run `neocloud init shop`, then `neocloud dev shop`, which prints a URL. Send a GET request to `api/hello` below it, such as `curl http://127.0.0.1:8080/apps/shop/api/hello`, to see `Hello from NeoCloud`. Neither `init` replaces files that are there already.

To roll back the programs, run the installer with `NEOC_VERSION` set to the version you recorded, or put your copies back. This does not roll back a database.

### Upgrade a server

These steps are for NeoCloud from NeoC2, such as v0.0.2, on PostgreSQL 16. **Never point NeoC2 at a database of the legacy NeoCloud.** Start with an empty one and [deploy the apps again](neocloud-parity.md).

The new version changes the current cluster in place, and going back means a restore of the backup. Plan for an outage from step 2 to the end of step 5, with time for a rollback. **The backup of step 3 is the recovery point:** a rollback loses everything written after it.

**Rehearse first, on another day.** On a separate Linux x64 computer, [restore](#roll-back-a-server) a recent backup into a disposable PostgreSQL 16 cluster, upgrade that copy, then practise the rollback. Keep it away from users, the production cluster and services that the apps call. Note how long each part takes, then delete the copy, which has real data.

You need the client tools of the newest PostgreSQL 16.

1. **Keep the old programs and settings.** Copy the old `neocloud` to another directory. Save its settings in a secret manager, apart from the database backup:
   - From v0.0.2: `NEOCLOUD_DATABASE_URL` and `NEOCLOUD_API_TOKEN`. It has no `NEOCLOUD_SECRET_KEY`.
   - From a newer version: also `NEOCLOUD_SECRET_KEY`, if you set one. Without it, the secrets in the backup cannot be read.

   Also record the list of apps from `GET /api/apps`, and some known data of each.
2. **Stop all writes.** Stop `neocloud` and everything else that writes to this cluster. Keep them stopped.
3. **Back up the whole cluster.** `pg_dumpall` includes the server's database, the database of each app and all roles. A dump of one database is not enough. Connect as the superuser:

   ```sh
   umask 077
   mkdir neocloud-backup
   pg_dumpall --host=CURRENT_HOST --username=postgres --file=neocloud-backup/cluster.sql
   (cd neocloud-backup && sha256sum cluster.sql > cluster.sql.sha256)
   ```

   If `pg_dumpall` fails, do not go on. The file has app data and password hashes. Encrypt it where you store it, and keep a copy of both files on another computer. Check that copy before you upgrade:

   ```sh
   (cd neocloud-backup && sha256sum --check cluster.sql.sha256)
   ```

   On macOS, use `shasum -a 256` instead of `sha256sum`. The checksum shows that the file has not changed. Only a restore, as in the rehearsal, shows that it can be used.
4. **Upgrade.** Install the new version and start it on the current cluster, with the same `NEOCLOUD_DATABASE_URL` and token, and the same secret key if there was one. Start only this server.
5. **Check before you let users in.** Compare `GET /api/apps` with your records. For each app, [`GET /api/apps/NAME/access`](../requirements/NEOCLOUD.md#restore-a-server), which is new after v0.0.2, must have `state` `running` and `problem` `null`. Open the apps and check known data in SQL and KV.

After v0.0.2, the server can keep secrets for apps. It needs `NEOCLOUD_SECRET_KEY` only for that, so an upgrade works without it. Before you store the first secret, [create the key once and back it up](../requirements/NEOCLOUD.md#keep-secrets), apart from the database backups. Then give the same key to the server at each start.

### Roll back a server

Never start an older version on a cluster that a newer one has used. Restore the backup into a fresh, empty PostgreSQL 16 cluster with the same bootstrap superuser, here `postgres`.

1. **Stop the new server.** Keep its cluster, but let nothing write to it.
2. **Check the backup, then restore it.** The fresh cluster has the role `postgres` already, so leave out only the first line that creates it:

   ```sh
   set -eu
   umask 077
   (cd neocloud-backup && sha256sum --check cluster.sql.sha256)
   LC_ALL=C awk '!done && $0 == "CREATE ROLE postgres;" { done = 1; next } { print }' \
     neocloud-backup/cluster.sql > neocloud-backup/restore.sql
   psql --no-psqlrc --set=ON_ERROR_STOP=1 --host=FRESH_HOST --username=postgres \
     --dbname=postgres --file=neocloud-backup/restore.sql
   ```

   If it stops with an error, do not go on. Fix the cause and restore into another empty cluster. The restore also brings back the old passwords, including that of `postgres`.
3. **Start the old version.** Use the old `neocloud` and its saved settings, but change the host and port in `NEOCLOUD_DATABASE_URL` to those of the fresh cluster. v0.0.2 needs only this URL and `NEOCLOUD_API_TOKEN`.
4. **Check before you let users in.** Compare `GET /api/apps` with your records, open each app and check its known data. v0.0.2 has no `/access`.

Everything written after the backup is missing, including apps deployed since. Keep the backup and the upgraded cluster until you no longer need them.

For a server in Docker, take and restore the backup in the same way and [change the image by its digest](neocloud-image.md#roll-back).

## Verify a download

Treat files from anywhere but the releases page as untrusted, and do not run them to find out what they are. On Linux, download a complete release into a new directory with [GitHub CLI](https://cli.github.com) and check it:

```sh
gh release download v0.0.2 --repo flying-dice/neoc2 --dir neoc2-v0.0.2
(cd neoc2-v0.0.2 && sha256sum --check SHA256SUMS)
```

With `gh` logged in to github.com and Python 3.11 or later, a trusted checkout of NeoC2 can also compare that directory with what GitHub has. This finds a consistent but foreign set of files, which checksums alone cannot:

```sh
python3 scripts/release_origin.py release v0.0.2 neoc2-v0.0.2
```

Then install from it with `NEOC_VERSION=v0.0.2` and `NEOC_RELEASE_DIR` set to the full path of that directory.

## Known gaps

- Releases are not signed. The checks rely on GitHub and on the accounts that can publish there.
- With both programs, all downloads are checked before the first is replaced, but the two are replaced one after the other. If that is interrupted, run the installer again.
- There is no native `neocloud` for Windows, and no release for Intel Macs, Windows ARM64 or Linux with musl.
- The installer does not back up, migrate or restart a server.

Maintainers check a candidate with the [release candidate guide](../release-candidate.md).
