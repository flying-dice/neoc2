# shellcheck shell=bash
# For run.sh, trace.sh and profile.sh: which command runs a benchmark on a runtime, and where its results go.

# CI's variables hold secrets, and perf.data keeps parts of the memory of what it watches. So programs we start get only these.
for name in $(compgen -e); do
    case $name in PATH | HOME | BENCH_TOOLS | BENCH_RESULTS | BEFORE | CORES) ;; *) export -n "${name?}" ;; esac
done

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
PATH=$(realpath -m -- "${BENCH_TOOLS:-$HOME/.cache/neoc-bench}")/bin:$PATH # the programs of pins.txt
known=(neoc node bun lute python openresty cpp)
copies=$(mktemp -d)
trap 'rm -rf "$copies"' EXIT

fail() {
    echo "$1" >&2
    exit 2
}

# command_of GROUP/NAME RUNTIME: puts the command into the array `command`. Fails if the benchmark has no program for that runtime.
# shellcheck disable=SC2034 # the other scripts use it
command_of() {
    local folder=$here/$1 release start=() extensions='' extension file override
    release=$(realpath -m -- "${CARGO_TARGET_DIR:-$here/../target}/release")
    case $2 in
    neoc | before)
        if [ "$2" = before ]; then
            [ -x "${BEFORE-}/neoc" ] || fail "BEFORE has to name a folder with a neoc from before the change."
            release=$(realpath -m -- "$BEFORE")
        fi
        start=("$release/neoc") extensions="luau lua"
        ;;
    lute) start=(lute run) extensions="luau lua" ;;
    node | bun) start=("$2") extensions=js ;;
    python) start=(python) extensions=py ;;
    openresty) start=(openresty) extensions=lua ;; # its LuaJIT, without the web server
    cpp) ;; # only through a file cpp.sh
    *) fail "Unknown runtime $2. Known are: ${known[*]}. BEFORE=DIR names an older neoc." ;;
    esac
    override=$folder/${2/before/neoc}.sh # RUNTIME.sh takes the place of the convention. An older neoc uses neoc.sh too.
    if [ -f "$override" ]; then
        command=(env "RELEASE=$release" sh "$override")
        return
    fi
    for extension in $extensions; do
        file=$folder/benchmark.$extension
        [ -f "$file" ] || continue
        if [ "$2" = lute ]; then # it refuses benchmark.luau beside benchmark.lua, so it gets a copy
            mkdir -p "$copies/$1" && cp "$file" "$copies/$1"
            file=$copies/$1/benchmark.$extension
        fi
        command=("${start[@]}" "$file")
        return
    done
    return 1
}

# results_of GROUP/NAME TOOL: a new, empty folder for what a tool finds out about a benchmark.
results_of() {
    [[ $1 =~ ^[a-z0-9-]+/[a-z0-9-]+$ && -d $here/$1 ]] || fail "There is no benchmark $1."
    local root folder
    root=$(realpath -m -- "${BENCH_RESULTS:-$here/results}") || exit # set -e does not reach into $(results_of ...)
    folder=$root/$1/$2
    [ "$(realpath -m -- "$folder")" = "$folder" ] || fail "$folder is a link or in one, so it is not cleared."
    rm -rf "$folder" && mkdir -p "$folder" && echo "$folder"
}
