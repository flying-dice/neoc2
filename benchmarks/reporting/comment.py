#!/usr/bin/env python3
"""comment.py FILE: puts a report on the merge request of this CI job, in place of the last one of the same job.

It needs the CI variable BENCH_COMMENT_TOKEN, because GitLab lets the token of a job only read merge requests. The token in this
variable is valid for a year: benchmarks/README.md says how to renew it.
"""
import json, os, sys, urllib.request
from pathlib import Path

MARKER = "<!-- neoc {CI_JOB_NAME} -->"  # how the next job of this name finds this comment


# TODO: clean-code - 0.95 - BOUNDARY: merge request code can read this token. Left on purpose: the owner wants the comment, and what GitLab offers
# without a token does not show the whole table. See the decision "Compare every change with other runtimes".
def call(method, path, body=None):
    """One request to GitLab."""
    headers = {"PRIVATE-TOKEN": os.environ["BENCH_COMMENT_TOKEN"], "Content-Type": "application/json"}
    data = json.dumps(body).encode() if body else None
    with urllib.request.urlopen(urllib.request.Request(os.environ["CI_API_V4_URL"] + path, data, headers, method=method), timeout=30) as answer:
        return json.load(answer)


def main(report):
    source = "Commit {CI_COMMIT_SHORT_SHA}. [Job]({CI_JOB_URL}), [all files]({CI_JOB_URL}/artifacts/browse).".format_map(os.environ)
    marker = MARKER.format_map(os.environ)
    text = "\n".join([marker, report.read_text(), source])
    merge_request = "/projects/{CI_PROJECT_ID}/merge_requests/{CI_MERGE_REQUEST_IID}".format_map(os.environ)
    # If CI tests the merged result, its commit is a temporary merge, and the first variable has the commit of the branch.
    source_sha = os.environ.get("CI_MERGE_REQUEST_SOURCE_BRANCH_SHA") or os.environ["CI_COMMIT_SHA"]
    if call("GET", merge_request)["sha"] != source_sha:
        return print("The merge request has a newer commit, so its report stays.")
    comments = f"{merge_request}/notes"
    me = call("GET", "/user")["id"]  # a token made anew, not renewed, is another user, who may not change the old comments
    page, old = 1, None
    while old is None and (notes := call("GET", f"{comments}?per_page=100&page={page}")):
        old = next((note["id"] for note in notes if note["author"]["id"] == me and note["body"].startswith(marker)), None)
        page += 1
    if old is None:
        call("POST", comments, {"body": text})
    else:
        call("PUT", f"{comments}/{old}", {"body": text})


if __name__ == "__main__":
    main(Path(sys.argv[1]))
