"""Checks that a complete local folder of release assets is what GitHub has for flying-dice/neoc2. Changes and runs nothing in it.

  release_origin.py release TAG FOLDER               against the published release TAG, such as v0.0.2
  release_origin.py evidence RUN_ID COMMIT FOLDER    against the artifact `release` of a successful run of release.yml
                                                     for a pushed branch evidence/release-vX.Y.Z or -vX.Y.Z-rc.N
                                                     at COMMIT, which is all 40 digits

Needs `gh`, logged in to github.com.
"""

import hashlib
import json
import re
import subprocess
import sys
import tempfile
import zipfile
import zlib
from pathlib import Path

import release

REPOSITORY = "flying-dice/neoc2"
WORKFLOW = ".github/workflows/release.yml"
BRANCH = "evidence/release-"
# What a file, an answer or an archive of the wrong form raises.
MALFORMED = (
    OSError, ValueError, LookupError, TypeError, AttributeError, EOFError, RuntimeError, zipfile.BadZipFile, zlib.error
)


def download(path, file):
    """Writes what GitHub has at `path` of the repository, whatever GH_HOST and GH_REPO say."""
    command = ["gh", "api", "--hostname", "github.com", f"repos/{REPOSITORY}/{path}"]
    try:
        done = subprocess.run(command, stdin=subprocess.DEVNULL, stdout=file, stderr=subprocess.PIPE, timeout=600)
    except FileNotFoundError:
        release.fail("gh is not installed")
    except subprocess.TimeoutExpired:
        release.fail(f"GitHub took too long for {path}")
    if done.returncode != 0:
        # Not the whole text, which can have the signed address of a download.
        code = re.search(rb"HTTP [0-9]{3}", done.stderr)
        reason = code[0].decode() if code else f"gh ended with {done.returncode}. Is it logged in to github.com?"
        release.fail(f"GitHub did not answer for {path}: {reason}")
    file.seek(0)


def api(path):
    with tempfile.TemporaryFile() as file:
        download(path, file)
        return json.load(file)


def expect(what, actual, expected):
    if actual != expected:
        release.fail(f"{what} is {actual!r}, not {expected!r}")


def digest(file):
    return f"sha256:{hashlib.file_digest(file, 'sha256').hexdigest()}"


def local_files(folder):
    """The size and digest of each by its name."""
    if not folder.is_dir():
        release.fail(f"{folder} is not a folder")
    release.verify(folder)
    found = {}
    for name in [*release.ASSETS, release.SUMS]:
        with open(folder / name, "rb") as file:
            found[name] = (folder / name).stat().st_size, digest(file)
    return found


def expect_names(names, local):
    """As lists, so that a name that is there twice is seen."""
    expect("the list of files on GitHub", sorted(names), sorted(local))


def compare_archive(file, local):
    with zipfile.ZipFile(file) as archive:
        entries = archive.infolist()
        expect_names([entry.filename for entry in entries], local)
        # All sizes before anything is unpacked.
        for entry in entries:
            expect(f"the size of {entry.filename} in the artifact", entry.file_size, local[entry.filename][0])
        for entry in entries:
            with archive.open(entry) as content:
                expect(f"the digest of {entry.filename} in the artifact", digest(content), local[entry.filename][1])


def check_release(tag, folder):
    if not release.TAG.fullmatch(tag):
        release.fail(f"{tag!r} is not a tag vX.Y.Z or vX.Y.Z-rc.N")
    local = local_files(folder)
    found = api(f"releases/tags/{tag}")
    expect("the tag of the release", found["tag_name"], tag)
    expect("whether the release is a draft", found["draft"], False)
    expect_names([asset["name"] for asset in found["assets"]], local)
    for asset in found["assets"]:
        expect(f"{asset['name']} on GitHub", (asset["size"], asset["digest"]), local[asset["name"]])
    print(f"{folder} is the release {tag} of {REPOSITORY}")


def check_evidence(run_id, commit, folder):
    if not re.fullmatch("[1-9][0-9]*", run_id):
        release.fail(f"{run_id!r} is not the ID of a run")
    if not re.fullmatch("[0-9a-f]{40}", commit):
        release.fail(f"{commit!r} is not a full commit")
    local = local_files(folder)
    run = api(f"actions/runs/{run_id}")
    expect("the commit of the run", run["head_sha"], commit)
    expect("the repository of the commit", run["head_repository"]["full_name"], REPOSITORY)
    # GitHub can put the ref behind it.
    expect("the workflow of the run", run["path"].partition("@")[0], WORKFLOW)
    expect("the event of the run", run["event"], "push")
    branch = run["head_branch"] or ""
    if not branch.startswith(BRANCH) or not release.TAG.fullmatch(branch[len(BRANCH):]):
        release.fail(f"the branch of the run is {branch!r}, not {BRANCH}vX.Y.Z or {BRANCH}vX.Y.Z-rc.N")
    expect("the status of the run", (run["status"], run["conclusion"]), ("completed", "success"))

    found = api(f"actions/runs/{run_id}/artifacts?name=release&per_page=100")
    expect("the number of artifacts `release`", (found["total_count"], len(found["artifacts"])), (1, 1))
    artifact = found["artifacts"][0]
    expect("the name of the artifact", artifact["name"], "release")
    expect("whether the artifact has expired", artifact["expired"], False)
    # A zip of these files is hardly larger than they are.
    if artifact["size_in_bytes"] > sum(size for size, _ in local.values()) + 1024 * 1024:
        release.fail(f"the artifact is too large for these files: {artifact['size_in_bytes']} bytes")
    with tempfile.TemporaryFile() as file:
        download(f"actions/artifacts/{artifact['id']}/zip", file)
        expect("the digest of the downloaded artifact", digest(file), artifact["digest"])
        file.seek(0)
        compare_archive(file, local)
    print(f"{folder} is the artifact of run {run_id} of {REPOSITORY}, a push of {branch} at {commit}")


def main(arguments):
    command = arguments[0] if arguments else ""
    try:
        if command == "release" and len(arguments) == 3:
            check_release(arguments[1], Path(arguments[2]))
        elif command == "evidence" and len(arguments) == 4:
            check_evidence(arguments[1], arguments[2], Path(arguments[3]))
        else:
            sys.exit(__doc__)
    except MALFORMED as problem:
        release.fail(f"cannot check {arguments[-1]}: {type(problem).__name__}: {problem}")


if __name__ == "__main__":
    main(sys.argv[1:])
