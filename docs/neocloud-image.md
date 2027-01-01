---
title: NeoCloud's image
description: Choose an image and verify the server. Explain when a fresh database is required.
editorial:
  status: existing
  kind: procedure
  section: Running a NeoCloud server
  audience: Server operators
  reviewer: luna
---

# NeoCloud's image

The image has the server `neocloud`, and `tini` to start it and pass signals on. CI builds and tests it for each architecture, but publishes nothing. A person publishes it to `flyingdice/neocloud` on Docker Hub, first as a candidate, and releases exactly the digest that was tested.

**It is not compatible with the older NeoCloud images in the same Docker Hub repository**, and cannot upgrade or reuse their database. Give it a new PostgreSQL, and [deploy the apps again](neocloud-parity.md).

| Tag | Use |
| --- | --- |
| `neoc2-COMMIT` | A release for both architectures, with the full SHA of the commit. Never moved |
| `candidate-COMMIT-RUN` | The same before its test, with the number of the CI run. Not for use |
| `sha-COMMIT-amd64`, `sha-COMMIT-arm64` | One architecture, as CI built it |
| `latest` | Optional. Moved only by a person, to a release |
| Older version tags | Belong to the older NeoCloud. Never move or reuse them |

## Build

In a clean checkout with its submodules, at the top of the repository. `VERSION` is the one in `[workspace.package]` of `Cargo.toml`:

```sh
docker build --file docker/neocloud.Dockerfile \
  --build-arg REVISION="$(git rev-parse HEAD)" --build-arg VERSION=0.0.1 --tag neocloud-local .
```

## Try an app

The image runs as user 65532, who must be able to read the folder. This app answers at `http://127.0.0.1:8080/apps/hello/`:

```sh
mkdir hello
echo '{ "app": "hello", "apis": ["@neocloud/http"] }' > hello/neocloud.json
echo 'require("@neocloud/http").on_request(function() return "Hello" end)' > hello/main.luau
docker run --rm --publish 127.0.0.1:8080:8080 \
  --mount "type=bind,source=$PWD/hello,target=/app,readonly" neocloud-local dev /app
```

## Serve

`serve` is what the image does without a command. It needs a dedicated PostgreSQL outside the container, which only one server may use at a time:

- The login needs `CREATEDB` and `CREATEROLE`, because each app gets a database and a login.
- The database in the URL must exist already. The login must own it, or have `CREATE` on it.
- `localhost` in the URL would be the container itself.

Set `NEOCLOUD_DATABASE_URL` and a long random `NEOCLOUD_API_TOKEN` in your environment, from where Docker takes them:

```sh
image=neocloud-local
docker run --detach --publish 127.0.0.1:8080:8080 -e NEOCLOUD_API_TOKEN -e NEOCLOUD_DATABASE_URL "$image"
```

The server has no HTTPS: keep the port on `127.0.0.1`, and put a proxy with HTTPS in front for other computers. Its connection to PostgreSQL has no TLS either, so keep that on a private network.

Check the token once the server runs. The first answer must be 401, and the second 200:

```sh
url=http://127.0.0.1:8080/api/apps
curl --silent --output /dev/null --write-out '%{http_code}\n' "$url"
printf 'Authorization: Bearer %s\n' "$NEOCLOUD_API_TOKEN" |
  curl --silent --output /dev/null --write-out '%{http_code}\n' --header @- "$url"
```

## Publish

Start with both archives of one successful run of [the workflow](../.github/workflows/neocloud-image.yml), already downloaded. **Never publish an artifact that nobody has reviewed**, with its commit and run. Docker must be logged in to an account that may push to `flyingdice/neocloud`. If `neoc2-COMMIT` or the candidate tag is on Docker Hub already, stop.

### 1. Push both architectures

Run this with `sh` as one script, next to the archives. It pushes only if both images are right:

```sh
set -eu
REVISION=FULL_SHA_OF_THE_REVIEWED_COMMIT
VERSION=0.0.1
image=flyingdice/neocloud:sha-$REVISION
for arch in amd64 arm64; do
  docker load --input "neocloud-linux-$arch.tar"
  found=$(docker image inspect --format '{{.Os}}/{{.Architecture}} {{index .Config.Labels "org.opencontainers.image.revision"}} {{index .Config.Labels "org.opencontainers.image.version"}}' "$image-$arch")
  test "$found" = "linux/$arch $REVISION $VERSION"
done
docker push "$image-amd64"
docker push "$image-arm64"
```

### 2. Make a candidate

Each push prints a digest. Make the candidate from these two, because tags can move:

```sh
docker buildx imagetools create --tag flyingdice/neocloud:candidate-COMMIT-RUN \
  flyingdice/neocloud@sha256:AMD64_DIGEST flyingdice/neocloud@sha256:ARM64_DIGEST
docker buildx imagetools inspect flyingdice/neocloud:candidate-COMMIT-RUN
```

The last command must show `linux/amd64` and `linux/arm64` with the same two digests. Record them and the digest at the top, that of the index.

### 3. Test the candidate by its digest

On GitHub, run [the workflow “NeoCloud candidate”](../.github/workflows/neocloud-candidate.yml) from the default branch, never from another one, with `sha256:INDEX_DIGEST` as its `digest`.

It checks that the index has both platforms. Then it runs `serve` by that digest on a native machine for each, with a new, empty PostgreSQL, and checks that the API answers 401 without the token and 200 with it. Both jobs, `serve amd64` and `serve arm64`, must succeed for this digest. **Otherwise, do not release it.**

### 4. Release the digest

Only after both tests, give the same index its permanent tag:

```sh
docker buildx imagetools create --tag flyingdice/neocloud:neoc2-COMMIT flyingdice/neocloud@sha256:INDEX_DIGEST
docker buildx imagetools inspect flyingdice/neocloud:neoc2-COMMIT
```

It must show the index digest that you tested. Run servers with `flyingdice/neocloud@sha256:INDEX_DIGEST`.

### Move `latest`

This is optional, and only for a release. First record the digest that `latest` has now. Whoever still pulls `latest` for the older NeoCloud gets this incompatible server. Afterwards, `latest` must show the same index digest:

```sh
docker buildx imagetools create --tag flyingdice/neocloud:latest flyingdice/neocloud@sha256:INDEX_DIGEST
docker buildx imagetools inspect flyingdice/neocloud:latest
```

## Roll back

Before each change of the image, stop the server and back up all of its PostgreSQL, with the logins: each app has a database of its own. Record the index digest that the backup belongs to.

To roll back, restore that backup into a new PostgreSQL, and run the recorded digest with it. Never reuse the database of the newer image. What was written after the backup is lost. If needed, move `latest` as above to the index digest of the good NeoC2 release.
