#!/usr/bin/env bash
set -eu
# Run inside a disposable Linux x64 container with the checkout at /src.
export HOME=$(mktemp -d)
cd "$HOME"
export TICKET=$1 NEOC_RELEASE_DIR=/assets NEOC_VERSION=v0.0.2
export PATH="$HOME/.neoc/bin:/usr/local/bin:/usr/bin:/bin"
cp /src/scripts/install.sh .
if [ "$1" != 15 ]; then bash install.sh neoc neocloud >/dev/null; fi
case "$1" in
  17)
    mkdir src
    echo 'local _, name = ...' > src/main.luau
    echo 'print(require("./format")(require("./greeting.txt"), name))' >> src/main.luau
    echo 'return function(g, n) return g .. ", " .. n .. "!" end' > src/format.luau
    printf Hello > src/greeting.txt ;;
  18)
    mkdir pears
    echo 'return function(n) return n .. " ripe pears" end' > pears/init.luau
    echo 'return {package={name="pears",version="1.2.0"}}' > manifest.luau ;;
  19)
    neocloud init shop >/dev/null
    cp shop/main.luau original ;;
esac
spotlight /src/spotlight/m32.ts "/out/neoc2-$1.webm"
