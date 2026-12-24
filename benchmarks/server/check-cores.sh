#!/usr/bin/env bash
# Fails if this job does not run on the cores as reserve-cores.sh leaves them: 4 and 5, the other half of each off, the clock at 3.4 GHz.
set -euo pipefail
cd /sys/devices/system/cpu
found="$(</sys/fs/cgroup/cpuset.cpus.effective) $(cat cpu{4,5}/topology/core_cpus_list cpu{4,5}/cpufreq/scaling_{min,max}_freq | xargs)"
if [ "$found" != "4-5 4 5 3400000 3400000 3400000 3400000" ]; then
    echo "The cores 4 and 5 are not reserved. Run benchmarks/server/reserve-cores.sh on the server. Found: $found" >&2
    exit 1
fi
