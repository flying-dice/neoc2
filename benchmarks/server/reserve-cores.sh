#!/usr/bin/env bash
# Keeps the cores 4 and 5 of our server for benches, until it restarts. The server runs it at every start, from /boot/config/go, as root.
# The runner with the tag `bench` starts its jobs in the group `bench`. Everything else runs on the other four cores.
set -euo pipefail
group=/sys/fs/cgroup/bench
cpu=/sys/devices/system/cpu

# Unraid removes a group with no process in it, so this one gets a process that does nothing.
mkdir -p $group/keep
if [ -z "$(<$group/keep/cgroup.procs)" ]; then
    setsid sleep infinity </dev/null >/dev/null 2>&1 &
    echo $! >$group/keep/cgroup.procs
fi
echo 4-5 >$group/cpuset.cpus
echo root >$group/cpuset.cpus.partition
# Before the rest, so that check-cores.sh does not find the cores as it wants them if this fails.
[ "$(<$group/cpuset.cpus.partition)" = root ] || { echo "The kernel does not give the cores 4 and 5 away." >&2; exit 1; }

for core in 4 5; do
    # A fixed clock, which the core also holds while all others are busy.
    echo 3400000 >$cpu/cpu$core/cpufreq/scaling_max_freq
    echo 3400000 >$cpu/cpu$core/cpufreq/scaling_min_freq
    # Its other half is off. If that is only idle, the core stalls at times: .journal/2026-12-23-stalls-on-a-reserved-core.md
    echo 0 >$cpu/cpu$((core + 6))/online
done
