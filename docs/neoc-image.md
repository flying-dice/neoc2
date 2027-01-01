---
title: neoc's image
description: Run a mounted script and check its output.
editorial:
  status: existing
  kind: procedure
  section: Scripts and packages
  audience: Luau developers
  reviewer: luna
---

# neoc's image

The image has the program `neoc`, the certificates that `neoc install` needs for HTTPS, and `tini` to start it and pass signals on. It has no packages: neither Rust's standard library nor Lute's. CI builds and tests it for each architecture, but publishes nothing. A person publishes it to `flyingdice/neoc` on Docker Hub, first as a candidate, and releases exactly the digest that was tested.

| Tag | Use |
| --- | --- |
| `neoc2-COMMIT` | A release for both architectures, with the full SHA of the commit. Never moved |
| `candidate-COMMIT-RUN` | The same before its test, with the number of the CI run. Not for use |
| `sha-COMMIT-amd64`, `sha-COMMIT-arm64` | One architecture, as CI built it |
| `latest` | Optional. Moved only by a person, to a release |
| Older version tags | Belong to earlier releases. Never move, reuse or delete them |

## Build

In a clean checkout with its submodules, at the top of the repository. `VERSION` is the one in `[workspace.package]` of `Cargo.toml`:

```sh
docker build --file docker/neoc.Dockerfile \
  --build-arg REVISION="$(git rev-parse HEAD)" --build-arg VERSION=0.0.1 --tag neoc-local .
```

## Run a script

What is behind the image is [the command line of `neoc`](command-line.md). It starts in `/work`, as user 65532, who must be able to read the scripts:

```sh
mkdir scripts
echo 'print(...)' > scripts/main.luau
docker run --rm --mount "type=bind,source=$PWD/scripts,target=/work,readonly" neoc-local main.luau pears
```

For questions about permissions, add `--interactive --tty`. The answer `always` is kept in `/home/neoc`, and is gone with the container.

## Install packages

`neoc install` changes the project, so mount it writable, and run as its owner. `/home/neoc` belongs to user 65532, so another user needs a temporary one there:

```sh
docker run --rm --user "$(id -u):$(id -g)" \
  --tmpfs "/home/neoc:uid=$(id -u),gid=$(id -g),mode=0700" \
  --mount "type=bind,source=$PWD/scripts,target=/work" neoc-local install example/pears
```

The image has no `git`. Packages from GitHub releases, archives and folders do not need it, but those from [any other Git repository](../requirements/features/022-install-packages-from-anywhere.feature) do. Git and SSH tools are optional: if you need such sources, add them in an image of your own on top of this one.

## Publish

Start with both archives of one successful run of [the workflow](../.github/workflows/neoc-image.yml), already downloaded. **Never publish an artifact that nobody has reviewed**, with its commit and run. Docker must be logged in to an account that may push to `flyingdice/neoc`. If `neoc2-COMMIT` or the candidate tag is on Docker Hub already, stop.

### 1. Push both architectures

Run this with `sh` as one script, next to the archives. It pushes only if both images are right:

```sh
set -eu
REVISION=FULL_SHA_OF_THE_REVIEWED_COMMIT
VERSION=0.0.1
image=flyingdice/neoc:sha-$REVISION
for arch in amd64 arm64; do
  docker load --input "neoc-linux-$arch.tar"
  found=$(docker image inspect --format '{{.Os}}/{{.Architecture}} {{index .Config.Labels "org.opencontainers.image.revision"}} {{index .Config.Labels "org.opencontainers.image.version"}}' "$image-$arch")
  test "$found" = "linux/$arch $REVISION $VERSION"
done
docker push "$image-amd64"
docker push "$image-arm64"
```

### 2. Make a candidate

Each push prints a digest. Make the candidate from these two, because tags can move:

```sh
docker buildx imagetools create --tag flyingdice/neoc:candidate-COMMIT-RUN \
  flyingdice/neoc@sha256:AMD64_DIGEST flyingdice/neoc@sha256:ARM64_DIGEST
docker buildx imagetools inspect flyingdice/neoc:candidate-COMMIT-RUN
```

The last command must show `linux/amd64` and `linux/arm64` with the same two digests. Record them and the digest at the top, that of the index.

### 3. Test the candidate by its digest

On GitHub, run [the workflow “neoc candidate”](../.github/workflows/neoc-candidate.yml) from the default branch, never from another one, with `sha256:INDEX_DIGEST` as its `digest`.

It checks that the index has both platforms. Then, on a native machine for each, it checks the version of that digest and runs a script from a read-only folder. Both jobs, `run amd64` and `run arm64`, must succeed for this digest.

Each job prints the `revision` of its image, but does not know which commit you reviewed. Compare it yourself: both must be the full SHA of the reviewed commit. **Otherwise, do not release it.**

### 4. Release the digest

Only after both tests, give the same index its permanent tag:

```sh
docker buildx imagetools create --tag flyingdice/neoc:neoc2-COMMIT flyingdice/neoc@sha256:INDEX_DIGEST
docker buildx imagetools inspect flyingdice/neoc:neoc2-COMMIT
```

It must show the index digest that you tested. Use `flyingdice/neoc@sha256:INDEX_DIGEST` in automation.

### Move `latest`

This is optional, and only for a release. First record the digest that `latest` has now, to go back to it if needed. Whoever pulls `latest` for the `neoc` from before this repository gets [another command line](command-line.md#coming-from-the-neoc-before-this-repository). Afterwards, `latest` must show the same index digest:

```sh
docker buildx imagetools create --tag flyingdice/neoc:latest flyingdice/neoc@sha256:INDEX_DIGEST
docker buildx imagetools inspect flyingdice/neoc:latest
```
