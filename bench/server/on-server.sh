# on-server.sh IMAGE COMMIT CORE COMMAND: the part of run.sh that runs on the server. Afterwards it leaves only the image there.
set -euo pipefail
stty -echo -onlcr
image=$1 commit=$2 core=$3 command=$4
case $core in [2-5]) ;; *) echo "CORE is 2, 3, 4 or 5: the server's own work needs the others." >&2; exit 2 ;; esac

bench=neoc-bench-core$core                 # the container, and the group of CPUs it runs in
groups=/sys/fs/cgroup
cpu=/sys/devices/system/cpu
other_half=$(cut -d, -f2 "$cpu/cpu$core/topology/core_cpus_list")
clock_limit_files=("$cpu"/cpu*/cpufreq/scaling_max_freq)
bench_khz=3400000                          # what every core can hold at once within the processor's power limit
state=/run/neoc-bench
mkdir -p $state

undo() (
    set +e
    trap '' HUP INT TERM
    timeout 60 docker rm --force "$bench" >/dev/null 2>&1
    for _ in {1..50}; do [ -d "$groups/$bench" ] || break; rmdir "$groups/$bench" 2>/dev/null || sleep 0.1; done
    [ ! -d "$groups/$bench" ] || echo "Core $core is not free again: remove the container $bench, then $groups/$bench." >&2
    flock 8
    if [ -f $state/saved-clock ] && flock --nonblock 7; then # no other bench needs the fixed clock
        while read -r file khz; do echo "$khz" >"$file"; done <$state/saved-clock
        rm $state/saved-clock
    fi
    flock --unlock 7
    flock --unlock 8
)

# Bash acts on a signal only between commands, and docker ignores a lost connection. `wait` ends at once.
# The command gets none of the locks, or it would keep them if this script is killed.
stoppable() { "$@" <&0 7>&- 8>&- 9>&- & wait $!; }

# Locks: 7 is shared by all benches that need the fixed clock, 8 is held while changing the clock, 9 is the core.
exec 7>$state/clock-users.lock 8>$state/clock.lock 9>"$state/core$core.lock"
flock --nonblock 9 || { echo "Core $core has a bench on it. Waiting." >&2; flock 9; }
undo # what a bench left behind that was killed outright, so that its core is still taken
trap undo EXIT
trap 'exit 130' HUP INT TERM

mkdir "$groups/$bench"
docker run --detach --name "$bench" --cgroup-parent "/$bench" --memory 4g --user dev --env CARGO_BUILD_JOBS=4 "$image" sleep infinity >/dev/null
stoppable docker exec --interactive "$bench" bash -s -- "$commit" >&2 <<'PREPARE'
set -euo pipefail
git clone --quiet https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2.git ~/neoc2
cd ~/neoc2
git checkout --quiet "$1"
git submodule --quiet update --init --depth 1
cargo build --quiet --release --package neoc-cli
bash bench/runtimes/setup.sh --guard
gcc -O2 -o ~/wake bench/server/wake.c
PREPARE

# From here on the core is the bench's alone: the kernel moves everything else to the other cores.
echo "$core,$other_half" >"$groups/$bench/cpuset.cpus"
echo root >"$groups/$bench/cpuset.cpus.partition"
grep -qx root "$groups/$bench/cpuset.cpus.partition" || { echo "The kernel does not give core $core away." >&2; exit 1; }
flock 8
flock --shared 7
if [ ! -f $state/saved-clock ]; then
    grep --with-filename . "${clock_limit_files[@]}" | tr : ' ' >$state/saving
    mv $state/saving $state/saved-clock
fi
for file in "${clock_limit_files[@]}"; do echo $bench_khz >"$file"; done
flock --unlock 8

docker exec --detach "$bench" taskset --cpu-list "$other_half" /home/dev/wake
stoppable timeout 30m docker exec --workdir /home/dev/neoc2 "$bench" taskset --cpu-list "$core" bash -c "$command"
