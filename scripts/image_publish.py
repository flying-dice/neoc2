"""Publish tested image pairs and advance latest only for the current stable release."""

import argparse
import json
import os
import re
import subprocess
import uuid

from image_build import assert_equal, docker
from release import api

REPOSITORY = "flying-dice/neoc2"
ARCHES = ("amd64", "arm64")
PROGRAMS = ("neoc", "neocloud")


def revision_for(tag):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise SystemExit("Expected a stable vX.Y.Z tag")
    os.environ["GITHUB_REPOSITORY"] = REPOSITORY
    info = api("releases/tags/" + tag)
    assert_equal((info["tag_name"], info["draft"], info["prerelease"]), (tag, False, False))
    sha = api("commits/" + tag)["sha"]
    if api(f"compare/{sha}...main?per_page=1")["status"] not in ("ahead", "identical"):
        raise SystemExit("Release is outside main")
    return sha


def inspect(ref, field="Manifest", optional=False):
    result = subprocess.run(["docker", "buildx", "imagetools", "inspect", ref, "--format",
                             "{{json ." + field + "}}"], text=True, capture_output=True)
    if result.returncode:
        if optional and result.stderr.strip().endswith(": not found"):
            return None
        raise SystemExit(result.stderr)
    return json.loads(result.stdout)


def verify_index(repo, digest, revision, version):
    ref = f"{repo}@{digest}"
    images = inspect(ref, "Image")
    assert_equal(sorted(images), ["linux/" + arch for arch in ARCHES])
    for config in images.values():
        labels = config["config"]["Labels"]
        assert_equal(labels["org.opencontainers.image.revision"], revision)
        assert_equal(labels["org.opencontainers.image.version"], version)
        assert_equal(config["config"]["User"], "65532:65532")


def commit_tag(revision, version):
    # The same source can be stamped and released under several versions.
    return f"neoc2-{revision}-{version}"


def prepare(repo, name, revision, version):
    # Never replace an existing release or commit index on retries.
    existing = {index["digest"] for tag in (version, "v" + version, commit_tag(revision, version))
                if (index := inspect(f"{repo}:{tag}", optional=True))}
    if len(existing) > 1:
        raise SystemExit(f"Conflicting tags on {repo}")
    if existing:
        digest = existing.pop()
    else:
        candidate = f"{repo}:candidate-{revision}-{uuid.uuid4().hex[:12]}"
        sources = []
        for arch in ARCHES:
            image = f"{candidate}-{arch}"
            docker("tag", f"local/{name}:{revision}-{arch}", image)
            docker("push", "--quiet", image)
            sources.append(repo + "@" + inspect(image)["digest"])
        docker("buildx", "imagetools", "create", "-t", candidate, *sources)
        digest = inspect(candidate)["digest"]
    verify_index(repo, digest, revision, version)
    return digest


def promote(repo, digest, tag, moving=False):
    ref = f"{repo}:{tag}"
    current = inspect(ref, optional=True)
    if current and not moving:
        assert_equal(current["digest"], digest)
    else:
        docker("buildx", "imagetools", "create", "-t", ref, f"{repo}@{digest}")
    assert_equal(inspect(ref)["digest"], digest)
    print(ref, digest, flush=True)


def publish(namespace, tag, revision):
    assert_equal(revision_for(tag), revision)
    images = {}
    for name in PROGRAMS:
        repo = f"{namespace}/{name}"
        images[repo] = prepare(repo, name, revision, tag[1:])
    assert_equal(revision_for(tag), revision)
    for repo, digest in images.items():
        for alias in (commit_tag(revision, tag[1:]), tag[1:], tag):
            promote(repo, digest, alias)
    if api("releases/latest")["tag_name"] == tag:
        for repo, digest in images.items():
            promote(repo, digest, "latest", moving=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("namespace", nargs="?", choices=["docker.io/flyingdice", "ghcr.io/flying-dice"])
    parser.add_argument("revision", nargs="?")
    args = parser.parse_args()
    if args.namespace:
        publish(args.namespace, args.tag, args.revision)
    else:
        print(revision_for(args.tag))
