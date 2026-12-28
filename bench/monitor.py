#!/usr/bin/env python3
"""monitor.py: fails if neoc on main became slower, and says so once, on the merge request that was merged last. For the job performance-on-main.

It counts instructions, which stay the same however busy the computer is: with check.sh, and for each program in benchmarks/ against the last run.
What it needs to know of that run is in bench/last.json, which CI keeps. As soon as a merge request waits for a shared runner, it stops and ends
with 75, and CI starts it again behind that job. It uses the token in BENCH_COMMENT_TOKEN.
"""
import hashlib, json, os, re, signal, subprocess, sys, threading, urllib.request
from pathlib import Path

TOKEN = "BENCH_COMMENT_TOKEN"
LAST = Path("bench/last.json")
CHECK = "bench/check.sh"
OVER_BASELINE = 3  # the exit status of check.sh if it could count everything
LIMIT = 1.02  # two runs of the same neoc differ by up to 0.5%, because the seeds of its hash tables do
PATIENCE = "2m"  # for one program, which takes 4 to 10 seconds
MADE_WAY = 75  # the exit status after which CI starts the job again
WAITS = 5  # seconds. A free runner takes a job sooner.


def call(method, path, body=None):
    """One request to GitLab about this project."""
    url = "{CI_API_V4_URL}/projects/{CI_PROJECT_ID}".format_map(os.environ) + path
    headers = {"PRIVATE-TOKEN": os.environ[TOKEN], "Content-Type": "application/json"}
    data = json.dumps(body).encode() if body else None
    with urllib.request.urlopen(urllib.request.Request(url, data, headers, method=method), timeout=30) as answer:
        return json.load(answer)


def merge_request_waits():
    pending = call("GET", "/jobs?scope[]=pending&per_page=100")
    return any(
        job["pipeline"]["source"] == "merge_request_event"
        and "github" not in (job.get("tag_list") or [])  # the dedicated watcher cannot use this runner
        and (job["queued_duration"] or 0) > WAITS
        for job in pending
    )


def make_way(measured):
    """Ends this script and all that it started when a merge request waits, whatever runs just then. Not once neoc is measured: the rest is short."""
    try:
        while not merge_request_waits():
            if measured.wait(WAITS):
                return
        why = "A merge request waits for a runner"
    except Exception as problem:  # without an answer, nobody knows whether one waits
        why = f"GitLab does not say whether a merge request waits ({problem})"
    if measured.is_set():
        return
    print(f"{why}, so this one makes way.", flush=True)
    os.killpg(0, signal.SIGTERM)


def run(*command):
    """The exit status of a command and what it printed."""
    environment = {name: value for name, value in os.environ.items() if name != TOKEN}
    done = subprocess.run(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, env=environment)
    return done.returncode, done.stdout


def must(*command):
    status, printed = run(*command)
    if status:
        sys.exit(f"{' '.join(command)} failed:\n{printed}")
    return printed


def set_up():
    """What before_script of .rust in .gitlab-ci.yml does. Here, so that it makes way for merge requests during this too."""
    must("apt-get", "update")
    must("apt-get", "install", "--yes", "--no-install-recommends", "ccache", "valgrind")
    os.environ["CCACHE_EXTRAFILES"] = must("bash", "-c", 'echo "$(c++ -print-prog-name=cc1plus):$(command -v as)"').strip()
    must("rustup", "toolchain", "install", "--no-self-update")


def check():
    """What check.sh has against this neoc, by case, and whether it could count everything."""
    status, printed = run("bash", CHECK)
    print(printed)
    if status not in (0, OVER_BASELINE):
        return {CHECK: "could not count, see the job"}, False
    return dict(re.findall(r"^FAIL (\S+): (.*)", printed, re.MULTILINE)), True


def count(program):
    """The instructions that neoc takes for a program, with its own start. None if the program fails or does not end."""
    valgrind = ["timeout", "--foreground", PATIENCE, "valgrind", "--tool=callgrind", "--callgrind-out-file=/dev/null"]
    status, printed = run(*valgrind, "target/release/neoc", str(program))
    if status:
        return print(f"{program} failed:\n{printed}")
    return int(re.search(r"Collected : (\d+)", printed)[1])


def compare(commit, last_counts):
    """The counts to compare with next time, the programs that fail, and those that became slower."""
    counts, broken, slower = {}, {}, {}
    for program in sorted(Path("benchmarks").glob("*/*/benchmark.lua*")):
        name = f"{program.parent.parent.name}/{program.parent.name}"
        text = hashlib.sha256(program.read_bytes()).hexdigest()
        last = last_counts.get(name)
        now = count(program)
        if now is None:
            broken[name] = "does not run any more, see the job"
            if last:
                counts[name] = last
            continue
        counts[name] = {"program": text, "instructions": now, "commit": commit}
        if not last or last["program"] != text:  # a program that was changed says nothing about neoc
            print(f"{name:24} {now:12,}      new")
            continue
        change = now / last["instructions"]
        print(f"{name:24} {now:12,} {change:7.3f}x")
        if change > LIMIT:
            slower[name] = f"takes {change:.2f} times as many instructions as at {last['commit'][:8]}"
    return counts, broken, slower


def merged_by(commit):
    """The merge request that put the commit on main, and does not just contain it."""
    for each in call("GET", f"/repository/commits/{commit}/merge_requests"):
        brought = commit in (each["merge_commit_sha"], each["squash_commit_sha"], each["sha"])
        if brought and each["state"] == "merged" and each["target_branch"] == os.environ["CI_DEFAULT_BRANCH"]:
            return each["iid"]


def comment(commit, last_commit, failures):
    merge_request = merged_by(commit)
    if not merge_request:
        return print("This commit came without a merge request, so there is nowhere to comment.")
    lines = ["**The performance monitor on main failed.**", "", "```", *failures, "```", ""]
    if last_commit:
        changes = f"{os.environ['CI_PROJECT_URL']}/-/compare/{last_commit}...{commit}"
        lines.append(f"Any of [the changes since the last run]({changes}) can be the reason, or an earlier one if a line names an older commit.")
    lines.append(f"[Job]({os.environ['CI_JOB_URL']})")
    call("POST", f"/merge_requests/{merge_request}/notes", {"body": "\n".join(lines)})


def main():
    if os.getpgrp() != os.getpid():
        os.setpgid(0, 0)  # so that make_way ends what this script started, and nothing else
    signal.signal(signal.SIGTERM, lambda *_: os._exit(MADE_WAY))
    measured = threading.Event()
    threading.Thread(target=make_way, args=[measured], daemon=True).start()
    commit = os.environ["CI_COMMIT_SHA"]
    if must("git", "ls-remote", "--exit-code", "origin", f"refs/heads/{os.environ['CI_COMMIT_BRANCH']}").split()[0] != commit:
        return print("There is a newer commit, whose own run measures this one too.")
    last = json.loads(LAST.read_text()) if LAST.exists() else {"commit": "", "counts": {}, "reported": []}
    if last["commit"] == commit:
        sys.exit("This commit was measured already, and comparing it with itself would tell nothing. See the first run of this job.")

    set_up()
    must("cargo", "build", "--release", "-p", "neoc-cli", "-p", "bench")
    over, complete = check()
    counts, broken, slower = compare(commit, last["counts"])
    measured.set()

    # What is over the baseline or fails stays so until someone changes it, so it is news only if the last run did not have it.
    lasting = {**over, **broken}
    failures = [f"{name}: {why}" for name, why in {**lasting, **slower}.items()]
    # First the comment: if that fails, the next run compares with the same counts as this one, and finds the same again.
    if slower or lasting.keys() - set(last["reported"]):
        comment(commit, last["commit"], failures)
    reported = set(lasting)
    if not complete:
        reported |= {name for name in last["reported"] if "/" not in name}  # the cases of check.sh, about which this run knows nothing
    LAST.write_text(json.dumps({"commit": commit, "counts": counts, "reported": sorted(reported)}))
    if failures:
        sys.exit("\n".join(["neoc became slower, or could not be measured:", *failures]))


if __name__ == "__main__":
    main()
