# NeoCloud's image

The image has only the server `neocloud`. A person publishes it to `flyingdice/neocloud` on Docker Hub. CI builds and tests it, but publishes nothing.

**It is not compatible with the older NeoCloud images in the same Docker Hub repository**, and cannot upgrade or reuse their database. Give it a new PostgreSQL, and [deploy the apps again](neocloud-parity.md).

| Tag | Use |
| --- | --- |
| `neoc2-COMMIT` | Both architectures, with the full SHA of the commit. Never moved |
| `sha-COMMIT-amd64`, `sha-COMMIT-arm64` | One architecture, as CI tested it |
| `latest` | Moved only by a person, after the checks below |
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
docker run --rm --init --publish 127.0.0.1:8080:8080 \
  --mount "type=bind,source=$PWD/hello,target=/app,readonly" neocloud-local dev /app
```

## Serve

`serve` needs a dedicated PostgreSQL outside the container, with a login that has `CREATEROLE` and `CREATEDB`. Only one server may use it at a time. In its URL, `localhost` would be the container itself. Set `NEOCLOUD_DATABASE_URL` and a long random `NEOCLOUD_API_TOKEN` in your environment, from where Docker takes them:

```sh
docker run --detach --init --name neocloud --publish 127.0.0.1:8080:8080 \
  -e NEOCLOUD_API_TOKEN -e NEOCLOUD_DATABASE_URL neocloud-local serve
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

Start with both archives of one successful run of [the workflow](../.github/workflows/neocloud-image.yml), already downloaded. **Never publish an artifact that nobody has reviewed**, with its commit and run. Docker must be logged in to an account that may push to `flyingdice/neocloud`. If `neoc2-COMMIT` is on Docker Hub already, stop.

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

Each push prints a digest. Make the common tag from these two, because tags can move:

```sh
docker buildx imagetools create --tag flyingdice/neocloud:neoc2-COMMIT \
  flyingdice/neocloud@sha256:AMD64_DIGEST flyingdice/neocloud@sha256:ARM64_DIGEST
docker buildx imagetools inspect flyingdice/neocloud:neoc2-COMMIT
```

The last command must show `linux/amd64` and `linux/arm64` with the same two digests. Record them and the digest at the top, that of the index. Run servers with `flyingdice/neocloud@sha256:INDEX_DIGEST`.

### Move `latest`

This is optional. First check `serve` and the token with the index digest on both architectures, and record the digest that `latest` has now. Whoever still pulls `latest` for the older NeoCloud gets this incompatible server. Afterwards, `latest` must show the same index digest:

```sh
docker buildx imagetools create --tag flyingdice/neocloud:latest flyingdice/neocloud@sha256:INDEX_DIGEST
docker buildx imagetools inspect flyingdice/neocloud:latest
```

## Roll back

Before each change of the image, stop the server and back up all of its PostgreSQL, with the logins: each app has a database of its own. Record the index digest that the backup belongs to.

To roll back, restore that backup into a new PostgreSQL, and run the recorded digest with it. Never reuse the database of the newer image. What was written after the backup is lost. If needed, move `latest` as above to the index digest of the good NeoC2 release.
