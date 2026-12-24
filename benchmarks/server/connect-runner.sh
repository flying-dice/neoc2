#!/usr/bin/env bash
# Lets our server run the CI job `benchmarks`, and lets that job comment on merge requests. The owner runs it once, signed in to `glab` and with
# SSH to the server: it makes a runner and a token for comments, and shows neither secret. What is there already stays.
set -euo pipefail
export GITLAB_HOST=gitlab.beluga-sirius.ts.net
project_id=114 # neoc2
project=projects/$project_id
server=${BENCH_SERVER:-root@enterprise.beluga-sirius.ts.net}

# One job at a time, in the group of processors that reserve-cores.sh keeps for it. The names are looked up as the server's other runner does it.
register='read -r CI_SERVER_TOKEN; export CI_SERVER_TOKEN; exec gitlab-runner register --non-interactive --name neoc-bench
    --url https://gitlab.beluga-sirius.ts.net --limit 1 --executor docker --docker-image rust:1.100.0-bookworm --docker-cgroup-parent /bench
    --docker-cap-add PERFMON --docker-memory 4g --docker-volumes /mnt/cache/appdata/gitlab-runner/cache:/cache
    --docker-dns 100.100.100.100 --docker-dns 1.1.1.1 --docker-dns-search beluga-sirius.ts.net'
runner_count=$(glab api "$project/runners?tag_list=bench" | jq length)
if [ "$runner_count" = 0 ]; then
    glab api user/runners -X POST -f runner_type=project_type -F project_id=$project_id -f description=neoc-bench -f tag_list=bench \
        -F run_untagged=false |
        jq --exit-status --raw-output .token | tr -d '\r' |
        ssh "$server" docker exec --interactive gitlab-runner sh -c "'${register//$'\n'/ }'" ||
        { echo "That failed. Delete the runner neoc-bench in GitLab before you run this again." >&2 && exit 1; }
fi

# TODO: clean-code - 0.95 - BOUNDARY: merge request code can read this token. Left on purpose: the owner wants the comment, and what GitLab
# offers without a token does not show the whole table. See the decision "Compare every change with other runtimes".
# The token can do what a reporter of the project may do, for a year. Then this makes a new one, once the variable is deleted.
# A variable limited to an environment does not reach the job, which has none. So only one for all environments counts.
variable=$(glab api --paginate "$project/variables" | jq --slurp --raw-output \
    'add[] | select(.key == "BENCH_COMMENT_TOKEN" and .environment_scope == "*") | "\(.variable_type), protected: \(.protected)"')
if [ -z "$variable" ]; then
    token=$(jq -n --arg expiry "$(date -d '+364 days' +%F)" '{name: "Bench report", scopes: ["api"], access_level: 20, expires_at: $expiry}' |
        glab api "$project/access_tokens" -X POST -H "Content-Type: application/json" --input - | jq --exit-status --raw-output .token | tr -d '\r')
    printf %s "$token" | glab api "$project/variables" -X POST -f key=BENCH_COMMENT_TOKEN -F value=@- -F masked_and_hidden=true >/dev/null
elif [ "$variable" != "env_var, protected: false" ]; then
    echo "The job cannot use the variable BENCH_COMMENT_TOKEN ($variable). Delete it in GitLab and run this again." >&2 && exit 1
fi

echo "The job \`benchmarks\` can run once the runner is online:"
glab api "$project/runners?tag_list=bench" | jq --raw-output '.[] | "runner \(.description): \(.status)" + if .paused then ", paused" else "" end'
glab api "$project/access_tokens?state=active" |
    jq --exit-status --raw-output '.[] | select(.name == "Bench report") | "token for the comments: until \(.expires_at)"' ||
    { echo "The token for the comments is no longer active. Delete the variable BENCH_COMMENT_TOKEN and run this again." >&2 && exit 1; }
