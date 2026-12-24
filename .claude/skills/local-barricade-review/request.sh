#!/usr/bin/env bash
# Prints what Barricade asks Claude and Codex about the commits of this branch, or nothing if something fails. It asks two things in one session:
#   request.sh functional    are there defects? With the rules and the change.
#   request.sh style         is the same change easy to read? Commit nothing between the two.
# The prompts are those of the Barricade that CI runs. It takes the rules from BARRICADE.md where the branch left main, so this does too.
set -euo pipefail
export MSYS_NO_PATHCONV=1 # or Git Bash on Windows takes REVISION:PATH for a list of paths

case ${1-} in
    functional | style) part=$1 ;;
    *) echo "usage: request.sh functional|style" >&2 && exit 2 ;;
esac
head=$(git rev-parse HEAD)
base=$(git merge-base origin/main "$head")
version=$(git show "$head:.gitlab-ci.yml" | sed -n 's|.*barricade/barricade@||p')

prompt() {
    glab api "projects/flying-dice%2Fbarricade/repository/files/prompts%2F$1.md/raw?ref=$version"
    echo
}

rules() {
    prompt review
    prompt project
    git show "$base:BARRICADE.md" | while IFS= read -r line || [[ -n $line ]]; do
        case $line in
            @*) git show "$base:${line#@}" ;;
            *) echo "$line" ;;
        esac
    done
}

change() {
    git diff --no-ext-diff --no-renames "$@" "$base" "$head" -- ':/!*.lock' # Barricade leaves out generated lock files too
}

request=$(
    set -e # which $( ) does not take over
    if [[ $part == functional ]]; then
        rules
        echo "files:"
        change --unified=25
        echo "requestedPaths:"
        change --name-only
    else
        echo "requestedPaths: those of the request before this one"
    fi
    echo "part: $part"
    prompt "$part"
)
echo "$request"
