#!/usr/bin/env bash
# trace.sh GROUP/NAME RUNTIME...: compares the system calls of runtimes on a benchmark, with strace. It leaves for each runtime:
# syscalls.txt (how many of each, and their time) and trace.txt (every single one, when, how long, on which file).
set -euo pipefail
. "$(dirname "$0")/common.sh"
[ $# -ge 2 ] || { sed -n '2,3s/^# //p' "$0" >&2 && exit 2; }
benchmark=$1 && shift
out=$(results_of "$benchmark" trace)

for runtime in "$@"; do
    command_of "$benchmark" "$runtime" || fail "$benchmark has no program for $runtime."
    mkdir "$out/$runtime"
    strace -f -c -o "$out/$runtime/syscalls.txt" "${command[@]}" >/dev/null
    strace -f -tt -T -yy -o "$out/$runtime/trace.txt" "${command[@]}" >/dev/null
    echo "== $runtime: ${command[*]}"
    cat "$out/$runtime/syscalls.txt"
    # A line is "PID TIME CALL(...) = RESULT <SECONDS>", or "PID TIME <... CALL resumed>...".
    awk '{ call = $3 == "<..." ? $4 : $3; sub(/\(.*/, "", call) }
        call ~ /^p?(read|write)(64)?$/ && match($0, /= [0-9]+ <[0-9.]+>$/) {
            name = call ~ /write/ ? "write" : "read"; calls[name]++; bytes[name] += substr($0, RSTART + 2)
        }
        END { for (name in calls) printf "%s: %d calls, %.0f bytes each on average\n", name, calls[name], bytes[name] / calls[name] }' \
        "$out/$runtime/trace.txt"
done
echo "Everything is in $out"
