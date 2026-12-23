#!/usr/bin/env bash
# run.sh 'COMMAND': runs it on the pushed commit you are on, in the dev container, in a new VM that is destroyed afterwards.
# Runs on the computer itself, in Git Bash on Windows. Needs Vagrant with Hyper-V on Windows, else with VirtualBox.
set -euo pipefail
cd "$(dirname "$0")"
[ $# -eq 1 ] || { sed -n '2,3s/^# //p' "$0" >&2; exit 2; }
commit=$(git rev-parse HEAD)
if [ -n "$(git status --porcelain)" ] || [ -z "$(git branch --remotes --contains "$commit" --list 'origin/*')" ]; then
    echo "Commit and push first: the VM gets its code from GitLab." >&2
    exit 2
fi
vagrant destroy --force >&2 # one that an interrupted run left behind
trap 'vagrant destroy --force >&2' EXIT
vagrant up --provider "$([ "${OS-}" = Windows_NT ] && echo hyperv || echo virtualbox)" >&2
vagrant ssh -- -T "bash -s -- $commit $(printf '%q' "$1")" <<'VM'
set -euo pipefail
git clone --quiet https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2.git >&2
cd neoc2
git checkout --quiet "$1" >&2
devcontainer up --workspace-folder . >/dev/null
devcontainer exec --workspace-folder . bash -c "$2" </dev/null
VM
