#!/usr/bin/env bash
# setup.sh: puts the programs of pins.txt into $BENCH_TOOLS/bin, for x86-64 Linux. Each is downloaded once per version and checked.
set -euo pipefail
tools=$(realpath -m -- "${BENCH_TOOLS:-$HOME/.cache/neoc-bench}")
cd "$(dirname "$0")"
mkdir -p "$tools/bin"
while read -r name version sha url program; do
    [[ $name != \#* ]] || continue
    dir=$tools/$name-$version-${sha:0:12}
    if [ ! -e "$dir/.unpacked" ]; then
        rm -rf "$dir" && mkdir "$dir"
        curl -fsSL --retry 3 --output "$dir/download" "$url"
        echo "$sha  $dir/download" | sha256sum --check --quiet
        case $url in
        *.zip) python3 -I -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$dir/download" "$dir" ;;
        *.deb) dpkg-deb --extract "$dir/download" "$dir" ;;
        *) tar --extract --file "$dir/download" --directory "$dir" ;;
        esac
        chmod +x "$dir/$program"
        rm "$dir/download" && touch "$dir/.unpacked"
    fi
    ln -sfn "$dir/$program" "$tools/bin/$name"
done <pins.txt
