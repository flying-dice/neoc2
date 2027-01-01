#!/usr/bin/env bash
# Installs neoc, neocloud or both from a GitHub release, after checking each download against the release's SHA256SUMS.
#
#   (set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash)
#   (set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash -s -- neocloud)
#   (set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash -s -- neoc neocloud)
#
# Arguments: the binaries to install, `neoc` and/or `neocloud` (default: neoc alone; `neocloud` alone installs NeoCloud only).
# Platforms: the release targets, Linux x86_64 and arm64 (glibc 2.36+ and libstdc++) and macOS arm64. On Windows,
# use install.ps1 (neoc only); piped from Windows CMD into bash.exe/wsl.exe it refuses and says so.
#
# Environment variables:
#   NEOC_INSTALL_DIR  where to install (default: ~/.neoc/bin)
#   NEOC_VERSION      the release to install, such as v0.0.2 or 0.0.2 (default: the latest release)

#   NEOC_RELEASE_DIR  local folder of trusted release assets, with NEOC_VERSION set

set -euo pipefail

# The script file when run by name; empty when the script arrives on stdin (`curl ... | bash -s`). Read here: inside a
# function bash reports "main" for a script on stdin.
ENTRY_SOURCE="${BASH_SOURCE[0]-}"

REPO="flying-dice/neoc2"
INSTALL_DIR="${NEOC_INSTALL_DIR:-$HOME/.neoc/bin}"
VERSION="${NEOC_VERSION:-latest}"

fail() {
    echo "error: $*" >&2
    exit 1
}

# The release target this machine runs: the suffix of the release's asset names.
detect_target() {
    local os arch
    os="$(uname -s)"
    arch="$(uname -m)"
    case "$arch" in
        x86_64 | amd64) arch="x86_64" ;;
        aarch64 | arm64) arch="aarch64" ;;
        *) fail "unsupported architecture: $arch (releases ship x86_64 and arm64)" ;;
    esac
    case "$os" in
        Linux) echo "$arch-unknown-linux-gnu" ;;
        Darwin)
            # a shell run under Rosetta on an Apple silicon Mac reports x86_64; the hardware is still arm64
            if [ "$arch" = "x86_64" ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = "1" ]; then
                arch="aarch64"
            fi
            [ "$arch" = "aarch64" ] ||
                fail "Intel Macs (x86_64 macOS) are not supported: releases ship macOS arm64 only"
            echo "$arch-apple-darwin"
            ;;
        *) fail "unsupported OS: $os (releases ship Linux and macOS binaries; on Windows use install.ps1)" ;;
    esac
}

# Windows CMD or PowerShell piping this script into the legacy `bash.exe` / `wsl.exe` launches a WSL distro whose shell is
# a child of WSL's `/init` relay (measured: /proc/$PPID/cmdline starts with exactly /init), and the person almost
# certainly wanted a native Windows install. The same pipeline typed in a WSL shell has a shell for a parent, and a
# script file run by name has an ENTRY_SOURCE; neither is refused.
refuse_windows_relay() {
    [ -n "${WSL_DISTRO_NAME:-}" ] || return 0
    [ -z "$ENTRY_SOURCE" ] || return 0
    local parent=""
    # the parent's first argument: everything before the first NUL (read returns 1 at EOF, with `parent` still set)
    IFS= read -r -d '' parent < "/proc/$PPID/cmdline" 2> /dev/null || true
    [ "$parent" = "/init" ] || return 0
    fail "this installer was piped into Linux from Windows (CMD running bash.exe or wsl.exe), so nothing was installed.
  Native NeoC for Windows: run this in PowerShell:
      irm https://raw.githubusercontent.com/$REPO/main/scripts/install.ps1 | iex
  Linux binaries (NeoC or NeoCloud): open a WSL shell first (run wsl), then run the curl command there."
}

resolve_version() {
    local tag
    if [ "$VERSION" != "latest" ]; then
        echo "v${VERSION#v}"
        return
    fi
    [ -z "${NEOC_RELEASE_DIR:-}" ] || fail "set NEOC_VERSION for local release assets"
    tag="$(curl -fsSL --proto "=https" --proto-redir "=https" "https://api.github.com/repos/$REPO/releases/latest" |
        sed -nE 's/.*"tag_name": *"([^"]+)".*/\1/p')"
    [ -n "$tag" ] || fail "could not resolve the latest release of $REPO"
    echo "$tag"
}

sha256() {
    if command -v sha256sum > /dev/null; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum > /dev/null; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        fail "neither sha256sum nor shasum is installed, so the download cannot be checked"
    fi
}

fetch() {
    if [ -n "${NEOC_RELEASE_DIR:-}" ]; then
        cp "$NEOC_RELEASE_DIR/$1" "$tmp/$1"
    else
        curl -fsSL --proto '=https' --proto-redir '=https' "$base/$1" -o "$tmp/$1"
    fi
}

main() {
    local binaries=("$@") target version base binary asset expected actual
    refuse_windows_relay
    [ ${#binaries[@]} -gt 0 ] || binaries=(neoc)
    for binary in "${binaries[@]}"; do
        case "$binary" in
            neoc | neocloud) ;;
            *) fail "unknown binary: $binary (choose neoc and/or neocloud)" ;;
        esac
    done

    if [ "${#binaries[@]}" -gt 2 ] || { [ "${#binaries[@]}" -eq 2 ] && [ "${binaries[0]}" = "${binaries[1]}" ]; }; then
        fail "choose each binary once"
    fi
    target="$(detect_target)"
    version="$(resolve_version)"
    base="https://github.com/$REPO/releases/download/$version"
    echo "Installing ${binaries[*]} $version for $target into $INSTALL_DIR"

    [[ "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || fail "invalid release version"
    mkdir -p "$INSTALL_DIR"
    tmp="$(mktemp -d "$INSTALL_DIR/.install.XXXXXXXX")"
    trap 'rm -rf "$tmp"' EXIT
    fetch SHA256SUMS || fail "missing SHA256SUMS for $version"

    # Verify the entire selection before replacing either program.
    for binary in "${binaries[@]}"; do
        asset="$binary-$target"
        expected="$(awk -v f="$asset" '$2 == f || $2 == "*" f {print $1}' "$tmp/SHA256SUMS")"
        [ -n "$expected" ] || fail "release $version has no $asset"
        fetch "$asset" || fail "download of $base/$asset failed"
        actual="$(sha256 "$tmp/$asset")"
        [ "$expected" = "$actual" ] || fail "checksum mismatch for $asset: expected $expected, got $actual"
        chmod 755 "$tmp/$asset"
        [ "$("$tmp/$asset" --version)" = "$binary ${version#v}" ] || fail "unexpected version of $asset"
        [ ! -d "$INSTALL_DIR/$binary" ] || fail "$INSTALL_DIR/$binary is a directory"
    done
    for binary in "${binaries[@]}"; do
        asset="$binary-$target"
        mv -f "$tmp/$asset" "$INSTALL_DIR/$binary"
        echo "  $INSTALL_DIR/$binary: $("$INSTALL_DIR/$binary" --version | head -n 1)"
    done

    case ":$PATH:" in
        *":$INSTALL_DIR:"*) ;;
        *)
            echo ""
            echo "$INSTALL_DIR is not on your PATH. Add it, for example in your shell profile:"
            echo "  export PATH=\"$INSTALL_DIR:\$PATH\""
            ;;
    esac
}

main "$@"
