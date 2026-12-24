#!/usr/bin/env bash
# run.sh [GROUP/NAME [RUNTIME...]]: compares the runtimes on a benchmark, or on all of them, with hyperfine. First on one core, then on two.
# CORES=1 or CORES=2 uses only that many. BEFORE=DIR also runs the neoc in DIR, from before a change.
set -euo pipefail
. "$(dirname "$0")/common.sh"

# The runtimes take turns, so that a busy moment of the machine slows all of them and not just one.
turns=10 runs=5
if [ $# -gt 0 ]; then benchmarks=("$1") && shift; else mapfile -t benchmarks < <(cd "$here" && dirname -- */*/{benchmark.*,neoc.sh} | sort -u); fi
runtimes=("$@")
if [ $# = 0 ]; then runtimes=(neoc ${BEFORE:+before} node lute python openresty cpp); fi

# Counting cycles, instructions and misses takes the capability PERFMON in a container. Without it there are times and memory.
metrics=all
hyperfine --style=none --shell=none --runs=1 --metrics=all true >/dev/null 2>&1 || metrics=default
mapfile -t processors < <(python3 -c 'import os; print(*sorted(os.sched_getaffinity(0)), sep="\n")')

for benchmark in "${benchmarks[@]}"; do
    out=$(results_of "$benchmark" run)
    commands=() first=
    for runtime in "${runtimes[@]}"; do
        command=$(command_of "$benchmark" "$runtime")
        [ -n "$command" ] || continue
        if ! { $command >"$out/$runtime.out" && cmp "$out/${first:-$runtime}.out" "$out/$runtime.out"; }; then
            echo "$benchmark: $runtime fails, or prints something else than ${first:-the others}." >&2
            [ "$runtime" = before ] || exit 1
            continue # neoc from before the change may lack what a new benchmark needs
        fi
        first=${first:-$runtime} # the next ones have to print the same
        commands+=(--command-name "$runtime" "$command")
    done
    for cores in ${CORES:-1 2}; do
        mkdir "$out/$cores-core"
        for turn in $(seq $turns); do
            taskset --cpu-list "$(IFS=, && echo "${processors[*]:0:cores}")" hyperfine --style=none --shell=none --warmup=1 --runs=$runs \
                --metrics=$metrics --export-json "$out/$cores-core/turn-$turn.json" "${commands[@]}" 2>"$out/$cores-core/warnings.txt" ||
                { cat "$out/$cores-core/warnings.txt" >&2 && exit 1; }
        done
    done
    echo "$benchmark: done" >&2
done
python3 "$here/reporting/report.py" "${benchmarks[@]}"
