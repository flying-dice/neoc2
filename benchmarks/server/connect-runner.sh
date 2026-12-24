#!/usr/bin/env bash
# Makes a runner in GitLab for the CI job `benchmarks`, and connects our server to it. The owner runs it once, signed in to `glab` and with SSH to
# the server. It does not show the runner's secret.
set -euo pipefail
export GITLAB_HOST=gitlab.beluga-sirius.ts.net
project=114 # neoc2
server=${BENCH_SERVER:-root@enterprise.beluga-sirius.ts.net}

# One job at a time, in the group of processors that reserve-cores.sh keeps for it. The names are looked up as the server's other runner does it.
register='read -r CI_SERVER_TOKEN; export CI_SERVER_TOKEN; exec gitlab-runner register --non-interactive --name neoc-bench
    --url https://gitlab.beluga-sirius.ts.net --limit 1 --executor docker --docker-image rust:1.100.0-bookworm --docker-cgroup-parent /bench
    --docker-cap-add PERFMON --docker-memory 4g --docker-volumes /mnt/cache/appdata/gitlab-runner/cache:/cache
    --docker-dns 100.100.100.100 --docker-dns 1.1.1.1 --docker-dns-search beluga-sirius.ts.net'
runner_count=$(glab api "projects/$project/runners?tag_list=bench" | jq length)
[ "$runner_count" = 0 ] || { echo "There is a runner with the tag bench already, and two would share the cores." >&2 && exit 1; }
glab api user/runners -X POST -f runner_type=project_type -F project_id=$project -f description=neoc-bench -f tag_list=bench \
    -F run_untagged=false |
    jq --exit-status --raw-output .token | tr -d '\r' |
    ssh "$server" docker exec --interactive gitlab-runner sh -c "'${register//$'\n'/ }'" ||
    { echo "That failed. If GitLab has a runner neoc-bench now, delete it before you run this again." >&2 && exit 1; }
