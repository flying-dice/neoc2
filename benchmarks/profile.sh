#!/usr/bin/env bash
# profile.sh GROUP/NAME RUNTIME...: compares what runtimes do with the processor and with memory on a benchmark. It leaves for each runtime:
# stat.txt (perf stat), perf.data and calls.txt (perf record and report), time.txt (GNU time) and heaptrack.* (allocations).
set -euo pipefail
. "$(dirname "$0")/common.sh"
[ $# -ge 2 ] || { sed -n '2,3s/^# //p' "$0" >&2 && exit 2; }
benchmark=$1 && shift
out=$(results_of "$benchmark" profile)

for runtime in "$@"; do
    command_of "$benchmark" "$runtime" || fail "$benchmark has no program for $runtime."
    mkdir "$out/$runtime"
    perf stat -d -o "$out/$runtime/stat.txt" -- "${command[@]}" >/dev/null
    perf record --quiet -g --call-graph dwarf -o "$out/$runtime/perf.data" -- "${command[@]}" >/dev/null
    perf report --stdio --no-children -g none -i "$out/$runtime/perf.data" >"$out/$runtime/calls.txt" 2>/dev/null
    /usr/bin/time -v -o "$out/$runtime/time.txt" "${command[@]}" >/dev/null
    heaptrack --output "$out/$runtime/heaptrack" "${command[@]}" >"$out/$runtime/heaptrack.log" 2>&1 ||
        echo "heaptrack does not work with $runtime: see $out/$runtime/heaptrack.log" >&2
    echo "== $runtime: ${command[*]}"
    grep -vE '^(#|$)' "$out/$runtime/stat.txt"
    grep -E 'Maximum resident|faults|context switches|File system' "$out/$runtime/time.txt"
    echo && grep -vE '^(#|$)' "$out/$runtime/calls.txt" | sed -n 1,15p
done
echo "Everything is in $out. To walk through the calls: perf report -i $out/$1/perf.data"
