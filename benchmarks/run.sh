#!/usr/bin/env bash
# run.sh [GROUP/NAME [RUNTIME...]]: compares the runtimes on a benchmark, or on all of them, with hyperfine. First on one core, then on two.
# RUNTIMES="neoc node" names the runtimes for all benchmarks. CORES=1 or CORES=2 uses only that many cores. BEFORE=DIR also runs the neoc in DIR, from before a change, wherever neoc runs.
set -euo pipefail
. "$(dirname "$0")/common.sh"

turns=50 # Each runtime runs once per turn, so that a busy moment of the machine slows all of them and not just one.
if [ $# -gt 0 ]; then
    benchmarks=(startup/empty) # always, because the report takes the start of a runtime off its other times
    [ "$1" = startup/empty ] || benchmarks+=("$1")
    shift
else
    mapfile -t benchmarks < <(cd "$here" && dirname -- */*/{benchmark.*,neoc.sh} | sort -u)
fi
named=("$@")
if [ $# = 0 ]; then read -ra named <<<"${RUNTIMES:-neoc node lute python openresty cpp}"; fi
runtimes=()
for runtime in "${named[@]}"; do
    [ "$runtime" != before ] || fail "Do not name before: BEFORE=DIR adds it, right after neoc, which it has to agree with."
    runtimes+=("$runtime")
    if [ "$runtime" = neoc ] && [ -n "${BEFORE-}" ]; then runtimes+=(before); fi
done

# Counting cycles, instructions and misses takes the capability PERFMON in a container. Without it there are times and memory.
metrics=all
hyperfine --style=none --shell=none --runs=1 --metrics=all true >/dev/null 2>&1 || metrics=default
mapfile -t processors < <(python3 -c 'import os; print(*sorted(os.sched_getaffinity(0)), sep="\n")')
: "${CORES:=1 2}"
[[ $CORES =~ ^(1|2|1 2)$ ]] || fail "CORES has to be 1, 2 or '1 2'."
[ "${CORES##* }" -le ${#processors[@]} ] || fail "There are not ${CORES##* } cores to run on, but ${#processors[@]}. Set CORES."

for benchmark in "${benchmarks[@]}"; do
    out=$(results_of "$benchmark" run)
    commands=() reversed=() first=
    for runtime in "${runtimes[@]}"; do
        command_of "$benchmark" "$runtime" || continue
        if ! { "${command[@]}" >"$out/$runtime.out" && cmp "$out/${first:-$runtime}.out" "$out/$runtime.out"; }; then
            echo "$benchmark: $runtime fails, or prints something else than ${first:-the others}." >&2
            [ "$runtime" = before ] || exit 1
            continue # neoc from before the change may lack what a new benchmark needs
        fi
        first=${first:-$runtime} # the next ones have to print the same
        run=(--command-name "$runtime" "${command[*]@Q}")
        commands+=("${run[@]}")
        reversed=("${run[@]}" "${reversed[@]}")
    done
    if [ -z "$first" ]; then
        [[ $benchmark = startup/empty && ${#benchmarks[@]} -gt 1 ]] || fail "$benchmark has no program for ${runtimes[*]}."
        continue # C++ cannot start empty, for example. Then the times of the other benchmark keep the start.
    fi
    for cores in $CORES; do
        mkdir "$out/$cores-core"
        for turn in $(seq $turns); do
            # Whoever runs right after neoc finds the processor used to its code. So every second turn goes the other way round.
            if ((turn % 2)); then order=("${commands[@]}"); else order=("${reversed[@]}"); fi
            taskset --cpu-list "$(IFS=, && echo "${processors[*]:0:cores}")" hyperfine --style=none --shell=none --runs=1 \
                --metrics=$metrics --export-json "$out/$cores-core/turn-$turn.json" "${order[@]}" 2>>"$out/$cores-core/warnings.txt" ||
                { cat "$out/$cores-core/warnings.txt" >&2 && exit 1; }
        done
    done
    echo "$benchmark: done" >&2
done
python3 "$here/reporting/report.py" "${benchmarks[@]}"
