# on-server.sh IMAGE COMMIT PAIR CORES COMMAND: the part of run.sh that runs on the server. After a clean end, all that it
# leaves there is the image, and empty lock files in /run/neoc-bench.
set -euo pipefail
stty -echo -onlcr
image=$1 commit=$2 pair=$3 cores=$4 command=$5
case $pair in 2-3 | 4-5) ;; *) echo "PAIR is 2-3 or 4-5: the server's own work needs the other cores." >&2; exit 2 ;; esac
case $cores in 1 | 2 | '1 2') ;; *) echo "CORES is 1, 2 or '1 2'." >&2; exit 2 ;; esac

bench=neoc-bench-cores$pair                # the container, its label, and the group of CPUs it runs in
group=/sys/fs/cgroup/$bench
cpu=/sys/devices/system/cpu
first=${pair%-*} second=${pair#*-}
other_halves=($((first + 6)) $((second + 6))) # the kernel does not list them while they are off, so this is checked below
bench_khz=3400000                          # what every core can hold at once within the processor's power limit
state=/run/neoc-bench
mkdir -p $state

# Locks: 7 is shared by all benches that need the fixed clock, 8 is held while changing clocks or switching CPUs, 9 is the pair of cores.
exec 7>$state/clock-users.lock 8>$state/clock.lock 9>"$state/cores$pair.lock"

is_off() { [ "$(cat "$1/online" 2>/dev/null)" = 0 ]; } # CPU 0 has no such file, and is always on
switch_other_halves() { # 0 is off, 1 is on
    for half in "${other_halves[@]}"; do echo "$1" >"$cpu/cpu$half/online"; done
}

restore_clock() {
    local failed=0
    while read -r file khz; do echo "$khz" >"$file" || failed=1; done <$state/saved-clock
    [ $failed = 0 ] && rm $state/saved-clock
}

undo() (
    set +e
    trap '' HUP INT TERM
    timeout 60 docker ps --all --quiet --filter "label=$bench" | timeout 60 xargs --no-run-if-empty docker rm --force >/dev/null
    for _ in {1..50}; do [ -d "$group" ] || break; rmdir "$group" 2>/dev/null || sleep 0.1; done
    [ ! -d "$group" ] || echo "The cores $pair are not free again: remove the container $bench, then $group." >&2
    flock 8
    switch_other_halves 1
    if [ -f $state/saved-clock ] && flock --nonblock 7; then # no other bench needs the fixed clock
        restore_clock || echo "The clock is not as it was. A killed bench left CPUs off, and the next one on its cores repairs that." >&2
    fi
    flock --unlock 7
    flock --unlock 8
)

# Bash acts on a signal only between commands, and docker ignores a lost connection. `wait` ends at once.
# The command gets none of the locks, or it would keep them if this script is killed.
stoppable() { "$@" <&0 7>&- 8>&- 9>&- & wait $!; }

flock --nonblock 9 || { echo "The cores $pair have a bench on them. Waiting." >&2; flock 9; }
undo # what a bench left behind that was killed outright, so that its cores are still taken
for core in "$first" "$second"; do
    halves=$core,$((core + 6))
    [ "$(<"$cpu/cpu$core/topology/core_cpus_list")" = "$halves" ] || { echo "Core $core is not CPUs $halves, or one is off." >&2; exit 1; }
done
trap undo EXIT
trap 'exit 130' HUP INT TERM

mkdir "$group"
docker run --init --detach --name "$bench" --label "$bench" --cgroup-parent "/$bench" --memory 4g --user dev --env CARGO_BUILD_JOBS=4 \
    "$image" sleep infinity >/dev/null
stoppable docker exec --interactive "$bench" bash -s -- "$commit" >&2 <<'PREPARE'
set -euo pipefail
git clone --quiet https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2.git ~/neoc2
cd ~/neoc2
git checkout --quiet "$1"
git submodule --quiet update --init --depth 1
cargo build --quiet --release --package neoc-cli
bash bench/runtimes/setup.sh --guard
PREPARE

# From here on the cores are the bench's alone: the kernel moves everything else to the other cores.
echo "$pair,${other_halves[0]},${other_halves[1]}" >"$group/cpuset.cpus"
echo root >"$group/cpuset.cpus.partition"
grep -qx root "$group/cpuset.cpus.partition" || { echo "The kernel does not give the cores $pair away." >&2; exit 1; }

flock 8
flock --shared 7
if [ ! -f $state/saved-clock ]; then # the lower limits first: restored in this order, none is ever above its upper one
    grep --with-filename . "$cpu"/cpu*/cpufreq/scaling_{min,max}_freq | tr : ' ' >$state/saving
    mv $state/saving $state/saved-clock
fi
for limit in "$cpu"/cpu*/cpufreq/scaling_{max,min}_freq; do
    is_off "${limit%/cpufreq/*}" || echo $bench_khz >"$limit"
done
# With its other half idle instead of off, a core stalls: .journal/2026-12-23-stalls-on-a-reserved-core.md
switch_other_halves 0
flock --unlock 8

status=0
for count in $cores; do
    if [ "$count" = 1 ]; then cpus=$first; else cpus=$pair; fi
    echo "== On $count of 2 cores"
    stoppable docker exec --workdir /home/dev/neoc2 "$bench" taskset --cpu-list "$cpus" timeout 30m bash -c "$command" || status=$?
done
exit $status
