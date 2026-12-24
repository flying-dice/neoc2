#!/usr/bin/env bash
# run.sh 'COMMAND': runs it on the pushed commit you have checked out, in an image from the dev container's Dockerfile, on cores of the
# bench server that nothing else uses: first on one core, then on two. CORES=1 or CORES=2 runs it on that many only.
# PAIR=2-3 takes those cores instead of 4-5. A bench waits for its pair. Needs SSH to the server as root.
set -euo pipefail
[ $# -eq 1 ] || { sed -n '2,4s/^# //p' "$0" >&2; exit 2; }
cd "$(dirname "$0")"
commit=$(git rev-parse HEAD)
if [ -n "$(git status --porcelain)" ] || [ -z "$(git branch --remotes --contains "$commit" --list 'origin/*')" ]; then
    echo "Commit and push first: the server gets its code from GitLab." >&2
    exit 2
fi
server=${BENCH_SERVER:-root@enterprise.beluga-sirius.ts.net}
image=$(ssh "$server" docker build --quiet --tag neoc-bench - <../../.devcontainer/Dockerfile)
# With a terminal (-tt), stopping this script or losing the connection stops the bench too, and gives the cores back.
exec ssh -tt "$server" "bash -c $(printf '%q ' "$(cat on-server.sh)" on-server.sh "$image" "$commit" "${PAIR:-4-5}" "${CORES:-1 2}" "$1")"
