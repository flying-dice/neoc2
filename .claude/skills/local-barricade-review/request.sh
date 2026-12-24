#!/usr/bin/env bash
# Prints what Barricade would ask Claude and Codex about the commits of this branch: all of it, or nothing if something fails.
# The prompts are those of the Barricade that CI runs. It takes the rules from BARRICADE.md where the branch left main, so this does too.
set -euo pipefail
export MSYS_NO_PATHCONV=1 # or Git Bash on Windows takes REVISION:PATH for a list of paths

base=$(git merge-base origin/main HEAD)
version=$(git show HEAD:.gitlab-ci.yml | sed -n 's|.*barricade/barricade@||p')

prompt() {
    glab api "projects/flying-dice%2Fbarricade/repository/files/prompts%2F$1.md/raw?ref=$version"
    echo
}

request=$(
    set -e # which $( ) does not take over
    prompt review
    prompt project
    git show "$base:BARRICADE.md" | while IFS= read -r line || [[ -n $line ]]; do
        case $line in
            @*) git show "$base:${line#@}" ;;
            *) echo "$line" ;;
        esac
    done
    echo
    echo "This input asks for both parts at once. Answer them in one JSON object."
    prompt functional
    prompt style
    echo "The requested paths are all files in this diff:"
    # Barricade leaves out generated lock files too.
    git diff --no-ext-diff --no-renames --unified=25 "$base" HEAD -- ':/!*.lock'
)
echo "$request"
