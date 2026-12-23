#!/usr/bin/env bash
# setup.sh [--guard]: installs the runtimes of pins.txt into $BENCH_TOOLS, on Debian 12 x86-64. Safe to run again.
# --guard installs only Lute and Go, and leaves building neoc to the caller.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
tools=${BENCH_TOOLS:-$HOME/.cache/neoc-bench}
jobs=${JOBS:-1}
mkdir -p "$tools/bin" "$tools/dl" "$tools/build"

packages="ca-certificates curl g++ python3"
[ "${1:-}" = --guard ] || packages="$packages git make cmake xz-utils libssl-dev zlib1g-dev libffi-dev libbz2-dev liblzma-dev libyaml-dev libsqlite3-dev libreadline-dev"
missing=""
for p in $packages; do dpkg -s "$p" >/dev/null 2>&1 || missing="$missing $p"; done
if [ -n "$missing" ]; then
	sudo=""; [ "$(id -u)" = 0 ] || sudo=sudo
	$sudo apt-get update -qq
	$sudo env DEBIAN_FRONTEND=noninteractive apt-get install -qq -y --no-install-recommends $missing >/dev/null
fi
g++ -O2 -static -x c "$here/spawn.c" -o "$tools/bin/spawn"

pin() { awk -v name="$1" -v field="$2" '$1 == name { print $field }' "$here/pins.txt"; }

# fetch NAME: downloads the pinned file, checks its SHA-256 and unpacks it into $dir, once.
fetch() {
	local version sha url file
	version=$(pin "$1" 2) sha=$(pin "$1" 3) url=$(pin "$1" 4)
	dir="$tools/$1-$version-${sha:0:12}"
	[ -e "$dir/.unpacked" ] && return
	file="$tools/dl/${url##*/}"
	curl -fsSL --retry 3 -o "$file" "$url"
	echo "$sha  $file" | sha256sum -c --quiet
	rm -rf "$dir" && mkdir -p "$dir"
	case "$file" in
		*.zip) python3 -I -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$file" "$dir" ;;
		*) tar -xf "$file" -C "$dir" ;;
	esac
	rm "$file" && touch "$dir/.unpacked"
}
link() { chmod +x "$1"; ln -sfn "$1" "$tools/bin/$2"; }

fetch lute; link "$dir/lute" lute
fetch go; link "$dir/go/bin/go" go
[ "${1:-}" = --guard ] && exit 0

fetch node; link "$dir/node-v$(pin node 2)-linux-x64/bin/node" node
fetch bun; link "$dir/bun-linux-x64/bun" bun
fetch deno; link "$dir/deno" deno

fetch lua; src="$dir/lua-$(pin lua 2)"
[ -x "$src/src/lua" ] || make -s -C "$src" -j"$jobs" linux >"$tools/build/lua.log" 2>&1
link "$src/src/lua" lua

src="$tools/luajit-$(pin luajit 2)"
if [ ! -x "$src/src/luajit" ]; then
	rm -rf "$src" && git clone -q "$(pin luajit 4)" "$src"
	git -C "$src" checkout -q "$(pin luajit 2)"
	make -s -C "$src" -j"$jobs" >"$tools/build/luajit.log" 2>&1
fi
link "$src/src/luajit" luajit

# CPython publishes source only: built as its own documentation says for release use (PGO and LTO).
fetch cpython; src="$dir/Python-$(pin cpython 2)"
if [ ! -x "$dir/install/bin/python3" ]; then
	(cd "$src" && ./configure --prefix="$dir/install" --enable-optimizations --with-lto && make -j"$jobs" && make install) >"$tools/build/cpython.log" 2>&1
fi
link "$dir/install/bin/python3" python3

# Ruby publishes source only. YJIT is built in (rustc is there) and, as by default, not switched on.
fetch ruby; src="$dir/ruby-$(pin ruby 2)"
if [ ! -x "$dir/install/bin/ruby" ]; then
	(cd "$src" && ./configure --prefix="$dir/install" --disable-install-doc && make -j"$jobs" && make install) >"$tools/build/ruby.log" 2>&1
fi
link "$dir/install/bin/ruby" ruby

# Upstream Luau, built as its release workflow builds it.
luau="$tools/luau-$(pin luau 2)"
if [ ! -x "$luau/luau" ]; then
	cmake -S "$root/vendor/luau" -B "$luau" -DCMAKE_BUILD_TYPE=Release >"$tools/build/luau.log"
	cmake --build "$luau" --target Luau.Repl.CLI -j "$jobs" >>"$tools/build/luau.log"
fi
link "$luau/luau" luau

rustup toolchain install "$(pin rust 2)" --profile minimal >/dev/null 2>&1
(cd "$root" && cargo build --release -p neoc-cli -j "$jobs")

{
	echo "neoc: $(sha256sum "$root/target/release/neoc" | cut -c1-16) (sha256 prefix of the binary), $(cd "$root" && rustc -V)"
	echo "neoc source: $(cd "$root" && find Cargo.toml Cargo.lock crates -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -c1-16) (hash of Cargo.* and crates/)"
	echo "luau: $(pin luau 2), vendor/luau, cmake Release"
	echo "lute: $("$tools/bin/lute" --version 2>&1 | head -1) (pin $(pin lute 2))"
	echo "lua: $("$tools/bin/lua" -v 2>&1)"
	echo "luajit: $("$tools/bin/luajit" -v 2>&1) commit $(pin luajit 2)"
	echo "python: $("$tools/bin/python3" -VV | tr '\n' ' ')"
	echo "node: $("$tools/bin/node" --version)"
	echo "bun: $("$tools/bin/bun" --version) ($("$tools/bin/bun" --revision))"
	echo "deno: $("$tools/bin/deno" --version | tr '\n' ' ')"
	echo "ruby: $("$tools/bin/ruby" -v)"
	echo "go: $("$tools/bin/go" version)"
	echo "rust: $(rustc +"$(pin rust 2)" -V)"
	echo "g++: $(g++ --version | head -1)"
	echo "cmake: $(cmake --version | head -1)"
	echo "system: Debian $(cat /etc/debian_version), $(uname -r), $(nproc) CPUs, $(awk '/MemTotal/ {print int($2/1024) " MB"}' /proc/meminfo), $(awk -F': ' '/model name/ {print $2; exit}' /proc/cpuinfo)"
} >"$tools/versions.txt"
cat "$tools/versions.txt"
