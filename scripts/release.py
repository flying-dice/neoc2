"""The steps of .github/workflows/release.yml that need more than a line of shell.

  release.py version           prints the version of a pushed branch evidence/release-vX.Y.Z or evidence/release-vX.Y.Z-rc.N,
                               and else the version of the workspace
  release.py verify-tag        checks the tag that was pushed, and prints its version
  release.py stamp VERSION     gives the workspace this version, in Cargo.toml and Cargo.lock, unless it has it already
  release.py checksums FOLDER  writes SHA256SUMS for the assets in FOLDER
  release.py verify FOLDER     checks that FOLDER has all assets with their SHA256SUMS, and nothing else
"""

import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SUMS = "SHA256SUMS"
WINDOWS = "x86_64-pc-windows-msvc"
UNIX = ["aarch64-apple-darwin", "aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"]
ASSETS = sorted([f"{program}-{target}" for program in ("neoc", "neocloud") for target in UNIX] + [f"neoc-{WINDOWS}.exe"])

NUMBER = "(?:0|[1-9][0-9]*)"
TAG = re.compile(rf"v({NUMBER}\.{NUMBER}\.{NUMBER}(?:-rc\.{NUMBER})?)")
WORKSPACE_VERSION = re.compile(r'(?m)^(\[workspace\.package\]\n(?:[^\[\n].*\n)*?version = ")([^"\n]+)')


def fail(problem):
    sys.exit(f"::error::{problem}" if "GITHUB_ACTIONS" in os.environ else f"error: {problem}")


# As bytes, so that Windows keeps the line endings.
def read(path):
    return path.read_bytes().decode()


def write(path, text):
    path.write_bytes(text.encode())


def workspace_version():
    found = WORKSPACE_VERSION.search(read(ROOT / "Cargo.toml"))
    return found[2] if found else fail("Cargo.toml has no version of the workspace")


def version_without_release():
    event, kind, name = (os.environ.get(f"GITHUB_{key}", "") for key in ("EVENT_NAME", "REF_TYPE", "REF_NAME"))
    prefix = "evidence/release-"
    if event == "push" and kind == "branch" and name.startswith(prefix):
        parsed = TAG.fullmatch(name[len(prefix):])
        if parsed:
            return parsed[1]
    return workspace_version()


def api(path,may_be_missing=False):
    """What GitHub has at `path` of this repository. `None` if it has nothing there and that is fine."""
    command = ["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"]
    done = subprocess.run(command, capture_output=True, text=True)
    if done.returncode == 0:
        return json.loads(done.stdout)
    if may_be_missing and "(HTTP 404)" in done.stderr:
        return None
    return fail(f"GitHub did not answer for {path}: {done.stderr.strip()}")


def verify_tag():
    """Asks GitHub, not the checkout, because a tag can change while the workflow runs."""
    ref = os.environ["GITHUB_REF"]
    tag = ref.removeprefix("refs/tags/")
    parsed = TAG.fullmatch(tag)
    if os.environ["GITHUB_EVENT_NAME"] != "push" or tag == ref or not parsed:
        fail(f"{ref!r} is not a pushed tag vX.Y.Z or vX.Y.Z-rc.N")
    event = json.loads(read(Path(os.environ["GITHUB_EVENT_PATH"])))
    if event.get("created") is not True or event.get("deleted") is not False:
        fail(f"{tag} was moved or deleted, and only a new tag is released")

    commit = os.environ["GITHUB_SHA"]
    target = api(f"git/ref/tags/{tag}")["object"]
    while target["type"] == "tag":
        target = api(f"git/tags/{target['sha']}")["object"]
    if target["sha"] != commit:
        fail(f"{tag} is at {target['sha']} now, not at {commit}")
    main = api("git/ref/heads/main")["object"]["sha"]
    if api(f"compare/{commit}...{main}?per_page=1")["status"] not in ("ahead", "identical"):
        fail(f"{tag} is at {commit}, which is not on main")
    if api(f"releases/tags/{tag}", may_be_missing=True):
        fail(f"{tag} has a release already")
    return parsed[1]


def stamp(version):
    """Changes only the packages of the workspace, so `--locked` still holds for all others."""
    old = workspace_version()
    if version == old:
        return
    if not TAG.fullmatch(f"v{version}"):
        fail(f"{version!r} is not a version to release")
    manifest = read(ROOT / "Cargo.toml")
    lock = read(ROOT / "Cargo.lock")
    members = re.search(r"(?m)^members = \[([^\]]*)\]", manifest)
    for member in re.findall(r'"([^"]+)"', members[1]):
        name = re.search(r'(?m)^name = "([^"]+)"', read(ROOT / member / "Cargo.toml"))[1]
        # One from a registry has its source behind the version.
        entry = rf'(\[\[package\]\]\nname = "{re.escape(name)}"\nversion = "){re.escape(old)}("\n)(?!source)'
        lock, count = re.subn(entry, rf"\g<1>{version}\g<2>", lock)
        if count != 1:
            fail(f"Cargo.lock has {count} packages {name} {old} of the workspace, not 1")
    write(ROOT / "Cargo.toml", WORKSPACE_VERSION.sub(rf"\g<1>{version}", manifest, count=1))
    write(ROOT / "Cargo.lock", lock)


def check_names(folder, expected):
    found = sorted(path.name for path in folder.iterdir())
    if found != sorted(expected):
        fail(f"{folder} has {found}, not {sorted(expected)}")
    for name in expected:
        if not (folder / name).is_file() or (folder / name).stat().st_size == 0:
            fail(f"{name} is empty or not a file")


def sums(folder):
    return "".join(f"{hashlib.sha256((folder / name).read_bytes()).hexdigest()}  {name}\n" for name in ASSETS)


def checksums(folder):
    check_names(folder, ASSETS)
    write(folder / SUMS, sums(folder))


def verify(folder):
    check_names(folder, [*ASSETS, SUMS])
    if read(folder / SUMS) != sums(folder):
        fail(f"{SUMS} does not match the assets")


def main(arguments):
    command = arguments[0] if arguments else ""
    if arguments == ["version"]:
        print(version_without_release())
    elif arguments == ["verify-tag"]:
        print(verify_tag())
    elif command == "stamp" and len(arguments) == 2:
        stamp(arguments[1])
    elif command == "checksums" and len(arguments) == 2:
        checksums(Path(arguments[1]))
    elif command == "verify" and len(arguments) == 2:
        verify(Path(arguments[1]))
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
