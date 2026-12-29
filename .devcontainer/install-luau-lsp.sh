#!/bin/sh
# Installs the language server for Luau with which the features ask what an editor gets. The only place with its version.
set -eu

version=1.71.0
case "$(uname -m)" in
x86_64)
    asset=luau-lsp-linux-x86_64.zip
    checksum=8da6ed202c577bca5907ba40d43eb8f50c8807f427a866622c8831fdc11418c2
    ;;
aarch64)
    asset=luau-lsp-linux-arm64.zip
    checksum=840f1a91119fccf677bedebc695bc7ec74cb72be130cab890d7dcc733517036b
    ;;
*)
    echo "no luau-lsp for $(uname -m)" >&2
    exit 1
    ;;
esac

folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
curl -fsSL --output "$folder/$asset" "https://github.com/JohnnyMorganz/luau-lsp/releases/download/$version/$asset"
echo "$checksum  $folder/$asset" | sha256sum --check
unzip -q "$folder/$asset" luau-lsp -d "$folder"
install -m 755 "$folder/luau-lsp" /usr/local/bin/luau-lsp
