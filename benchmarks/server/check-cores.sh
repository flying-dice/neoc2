#!/usr/bin/env bash
# Fails if this job does not run on the cores of reserve-cores.sh: 4 and 5, with the other half of each switched off.
set -euo pipefail
cores=$(cd /sys/devices/system/cpu && cat cpu{4,5}/topology/core_cpus_list | xargs)
allowed=$(</sys/fs/cgroup/cpuset.cpus.effective)
if [ "$allowed $cores" != "4-5 4 5" ]; then
    echo "The cores 4 and 5 are not reserved. Run benchmarks/server/reserve-cores.sh on the server." >&2
    exit 1
fi
