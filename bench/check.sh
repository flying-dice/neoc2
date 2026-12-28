#!/usr/bin/env bash
# Instructions per operation, Rust against C++ and against baseline.txt. --update rewrites that.
# baseline.txt holds the tools, then per case its name, Rust's count and C++'s. Only Rust's is compared with.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -q -p bench
baseline=bench/baseline.txt
tools="rustc: $(rustc -V)
c++: $(${CXX:-c++} --version | head -n 1)${CXXFLAGS:+ $CXXFLAGS}
libc: $(getconf GNU_LIBC_VERSION)
valgrind: $(valgrind --version)
arch: $(uname -m)"
count() { # SIDE CASE N: instructions of the whole process
    valgrind --tool=callgrind --callgrind-out-file=/dev/null \
        "${CARGO_TARGET_DIR:-target}/release/bench" "$@" 2>&1 >/dev/null |
        awk '/Collected :/ { n = $NF } END { if (!n) exit 1; print n }' ||
        { echo "FAIL: bench $* did not run" >&2 && return 1; }
}
measured=
for case in one add typed u64 object size loop start; do
    n1=100000 n2=1100000
    if [[ $case = start ]]; then n1=10 n2=110; fi
    line=$case
    for side in rust cpp; do
        i1=$(count "$side" "$case" "$n1")
        i2=$(count "$side" "$case" "$n2")
        line+=" $(awk "BEGIN { printf \"%.3f\", ($i2 - $i1) / ($n2 - $n1) }")"
    done
    measured+="$line"$'\n'
done
if [[ ${1-} = --update ]]; then printf '%s\n%s' "$tools" "$measured" >"$baseline"; fi
recorded=$(grep '^[a-z+]*: ' "$baseline" || true)
if [[ $recorded != "$tools" ]]; then
    printf 'FAIL: no baseline, or one made with other tools.\nRecorded in %s:\n%s\nNow:\n%s\n' "$baseline" "${recorded:-none}" "$tools" >&2
    echo 'To make a baseline with these tools: bash bench/check.sh --update' >&2
    exit 1
fi
# A call may gain 1 instruction, with 0.05 for fractions; `start` 0.5%. Rust may take 1% over C++.
awk '
    function fail(name, why) { failures = failures "FAIL " name ": " why "\n" }
    NR == FNR { if ($1 !~ /:$/) base[$1] = $2; next }
    FNR == 1 { printf "%-6s %12s %12s %9s %12s\n", "case", "Rust", "C++", "Rust-C++", "baseline" }
    {
        seen[$1] = 1
        printf "%-6s %12.3f %12.3f %+9.3f %12s\n", $1, $2, $3, $2 - $3, $1 in base ? base[$1] : "-"
        if (!($1 in base)) fail($1, "not in the baseline")
        else if ($1 == "start" ? $2 > base[$1] * 1.005 : $2 > base[$1] + 1.05)
            fail($1, sprintf("Rust rose by %.3f (%.2f%%)", $2 - base[$1], 100 * ($2 / base[$1] - 1)))
        if ($2 > $3 * 1.01) fail($1, "Rust takes over 1% more than C++")
    }
    END {
        for (name in base) if (!(name in seen)) fail(name, "not measured")
        printf "%s", failures
        exit failures != "" ? 3 : 0 # 1 is for what could not be counted
    }
' "$baseline" <(printf '%s' "$measured")
