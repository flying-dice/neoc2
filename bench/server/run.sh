#!/usr/bin/env bash
# run.sh COMMIT 'COMMAND': runs it on that pushed commit, in an image from this checkout's dev container Dockerfile, on cores of the bench
# server that nothing else uses: first on one core, then on two. CORE_COUNTS=1 or CORE_COUNTS=2 runs it on that many only. PAIR=2-3 takes
# those cores instead of 4-5. A bench waits for its pair. It signs in to the server as root, so start it from a checkout of main.
set -euo pipefail
[ $# -eq 2 ] || { sed -n '2,4s/^# //p' "$0" >&2; exit 2; }
cd "$(dirname "$0")"
git fetch --quiet origin
commit=$(git rev-parse --verify "$1^{commit}")
if [ -z "$(git branch --remotes --contains "$commit" --list 'origin/*')" ]; then
    echo "Push $1 first: the server gets its code from GitLab." >&2
    exit 2
fi
echo "Measuring $(git log -1 --format='%h %s' "$commit")" >&2
server=${BENCH_SERVER:-root@enterprise.beluga-sirius.ts.net}
image=$(ssh "$server" docker build --quiet --tag neoc-bench - <../../.devcontainer/Dockerfile)
# With a terminal (-tt), stopping this script or losing the connection stops the bench too, and gives the cores back.
exec ssh -tt "$server" "bash -c $(printf '%q ' "$(cat on-server.sh)" on-server.sh "$image" "$commit" "${PAIR:-4-5}" "${CORE_COUNTS:-1 2}" "$2")"
