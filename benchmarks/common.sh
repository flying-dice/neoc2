# shellcheck shell=bash
# For run.sh, trace.sh and profile.sh: which command runs a benchmark on a runtime.

# CI's variables hold secrets, and perf.data keeps parts of the memory of what it watches. So the script starts again with only these variables.
if [ -z "${BENCH_CLEAN-}" ]; then
    kept=(BENCH_CLEAN=1 "PATH=$PATH" "HOME=$HOME")
    for name in BENCH_TOOLS BENCH_RESULTS BEFORE CORES; do
        [ -z "${!name-}" ] || kept+=("$name=${!name}")
    done
    exec env -i "${kept[@]}" bash "$0" "$@"
fi

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
tools=${BENCH_TOOLS:-$HOME/.cache/neoc-bench}
export PATH=$tools/bin:$PATH # the programs of pins.txt
known=(neoc before node bun lute python openresty cpp)

# command_of GROUP/NAME RUNTIME: prints the command, or nothing if the benchmark has no program for that runtime.
command_of() {
    local folder=$here/$1 release start extensions extension file override
    release=$(realpath "$here/../target/release")
    case $2 in
    neoc) start=$release/neoc extensions="luau lua" ;;
    before) release=$(realpath "$BEFORE") start=$release/neoc extensions="luau lua" ;; # neoc from before a change
    lute) start="lute run" extensions="luau lua" ;;
    node | bun) start=$2 extensions=js ;;
    python) start=python extensions=py ;;
    openresty) start=openresty extensions=lua ;; # its LuaJIT, without the web server
    cpp) start='' extensions='' ;; # only through a file cpp.sh
    *) echo "Unknown runtime $2. Known are: ${known[*]}" >&2 && return 2 ;;
    esac
    override=$folder/${2/before/neoc}.sh # RUNTIME.sh takes the place of the convention. An older neoc uses neoc.sh too.
    if [ -f "$override" ]; then
        echo "env RELEASE=$release sh $override"
        return
    fi
    for extension in $extensions; do
        file=$folder/benchmark.$extension
        [ -f "$file" ] || continue
        if [ "$2" = lute ]; then # it refuses benchmark.luau beside benchmark.lua, so it gets a copy
            rm -rf "$tools/lute/$1" && mkdir -p "$tools/lute/$1" && cp "$file" "$tools/lute/$1"
            file=$tools/lute/$1/benchmark.$extension
        fi
        echo "$start $file"
        return
    done
}

# needed_command_of GROUP/NAME RUNTIME: the same, but fails if there is none.
needed_command_of() {
    local command
    command=$(command_of "$@") || return
    [ -n "$command" ] || { echo "$1 has no program for $2." >&2 && return 2; }
    echo "$command"
}

# results_of GROUP/NAME TOOL: a new, empty folder for what a tool finds out about a benchmark.
results_of() {
    [ -d "$here/$1" ] || { echo "There is no benchmark $1." >&2 && return 2; }
    local folder=${BENCH_RESULTS:-$here/results}/$1/$2
    rm -rf "$folder" && mkdir -p "$folder" && echo "$folder"
}
