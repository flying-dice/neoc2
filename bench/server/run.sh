#!/usr/bin/env bash
# run.sh 'COMMAND': runs it on the pushed commit you are on, in the dev container, on a core of the bench server that nothing else uses.
# CORE=2, 3, 4 or 5 chooses the core, 5 if not set. A bench waits for its core. Needs SSH to the server as root.
set -euo pipefail
[ $# -eq 1 ] || { sed -n '2,3s/^# //p' "$0" >&2; exit 2; }
cd "$(dirname "$0")"
commit=$(git rev-parse HEAD)
if [ -n "$(git status --porcelain)" ] || [ -z "$(git branch --remotes --contains "$commit" --list 'origin/*')" ]; then
    echo "Commit and push first: the server gets its code from GitLab." >&2
    exit 2
fi
server=${BENCH_SERVER:-root@enterprise.beluga-sirius.ts.net}
image=$(ssh "$server" docker build --quiet --tag neoc-bench - <../../.devcontainer/Dockerfile)
# With a terminal (-tt), stopping this script or losing the connection stops the bench too, and gives the core back.
exec ssh -tt "$server" "bash -c $(printf '%q ' "$(cat on-server.sh)" on-server.sh "$image" "$commit" "${CORE:-5}" "$1")"
