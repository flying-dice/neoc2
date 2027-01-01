---
title: Install NeoC2
description: Install neoc on Windows x64, or both neoc and neocloud on Linux x64, Linux ARM64 and Apple silicon Macs.
editorial:
  status: existing
  kind: procedure
  section: Installation
  audience: New users
  reviewer: luna
---

# Install NeoC2

For step-by-step CLI instructions, choose [Windows](./start/windows.md), [Linux](./start/linux.md) or [macOS](./start/macos.md).

Download [a release](https://github.com/flying-dice/neoc2/releases) or use the scripts below. You need no Rust toolchain. The scripts check each file against the SHA256SUMS of the same release and check its version before replacing a program. The checksums detect damaged downloads. They come from the same publisher as the binaries.

| Platform | Asset suffix | Programs |
| --- | --- | --- |
| Linux x64 with glibc 2.36+ and libstdc++ | `x86_64-unknown-linux-gnu` | neoc, neocloud |
| Linux ARM64 with glibc 2.36+ and libstdc++ | `aarch64-unknown-linux-gnu` | neoc, neocloud |
| Apple silicon | `aarch64-apple-darwin` | neoc, neocloud |
| Windows x64 | `x86_64-pc-windows-msvc.exe` | neoc |

## Bash on Linux or macOS

**Before you install** The installer replaces each selected program in `$HOME/.neoc/bin` by default. To keep an existing copy, set `NEOC_INSTALL_DIR` to a separate folder first. Use that folder in the version and PATH commands below.

Choose one command. The first installs only the bare CLI, the second only the server, and the third both.

```sh
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash)
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash -s -- neocloud)
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash -s -- neoc neocloud)
```

Add `$HOME/.neoc/bin` to PATH in your shell profile. To check the CLI now, run `"$HOME/.neoc/bin/neoc" --version`. For the server use `"$HOME/.neoc/bin/neocloud" --help`.

## PowerShell on Windows x64

**Before you install** The installer replaces each selected program in `%USERPROFILE%\.neoc\bin` by default. To keep an existing copy, set `NEOC_INSTALL_DIR` to a separate folder first. Use that folder in the version and PATH commands below.

```powershell
irm https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.ps1 | iex
& "$HOME\.neoc\bin\neoc.exe" --version
```

Add `%USERPROFILE%\.neoc\bin` to the user PATH to run `neoc` by name. Close running copies before upgrading.

## Upgrade or roll back

To keep installations separate, set `NEOC_INSTALL_DIR` to a dedicated folder before installing. Set `NEOC_VERSION` to an exact tag such as `v0.0.2` to select a release, or leave it unset for the latest stable release. Rerun the installer to upgrade. It leaves projects, packages and configuration alone. To use an offline copy, set both `NEOC_VERSION` and `NEOC_RELEASE_DIR`, the directory containing trusted assets and their SHA256SUMS.

Install [Rust standard library and Lute packages](command-line.md#choose-aliases) separately. Installing the server does not start it. Use a dedicated PostgreSQL database for a new server. For a NeoC2 server upgrade, stop the server and [back up the database cluster](neocloud-image.md#roll-back) first. Reinstalling a binary does not roll back a database.
