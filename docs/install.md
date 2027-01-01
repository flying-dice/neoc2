---
title: Install NeoC2
description: Select a release by platform and check its version. The Windows x64 release offers neoc only. Show the Linux and macOS options for NeoCloud.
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

The default directory is shared with the legacy installer. If you still use that runtime, set `NEOC_INSTALL_DIR` to a separate directory before installing. Set `NEOC_VERSION` to an exact tag such as `v0.0.2` to select a release, or leave it unset for the latest stable release. Rerun the installer to upgrade. It leaves projects, packages and configuration alone. To use an offline copy, set both `NEOC_VERSION` and `NEOC_RELEASE_DIR`, the directory containing trusted assets and their SHA256SUMS.

Review the [CLI changes](command-line.md) before switching existing projects. Rust std and Lute are separate packages. Installing the server does not start it. Use a fresh PostgreSQL database for a move from legacy NeoCloud. For a NeoC2 server upgrade, stop the server and [back up the database cluster](neocloud-image.md#roll-back) first. Reinstalling a binary does not roll back a database.
