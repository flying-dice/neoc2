# NeoCloud's server alone. From the top of the repository, with its submodule:
#   docker build -f docker/neocloud.Dockerfile --build-arg REVISION=COMMIT --build-arg VERSION=0.0.1 .
# `serve` needs NEOCLOUD_DATABASE_URL and NEOCLOUD_API_TOKEN. For one app: docker run -v ./shop:/shop:ro IMAGE dev /shop

FROM rust:1.100.0-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 AS build
WORKDIR /src
# Without rust-toolchain.toml, for which rustup would install components and targets that only tests need.
COPY . .
RUN cargo build --locked --release -p neocloud --bin neocloud

# It has libstdc++6 already, which its `apt` needs too.
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
ARG REVISION
ARG VERSION
LABEL org.opencontainers.image.source="https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2" \
      org.opencontainers.image.revision="$REVISION" \
      org.opencontainers.image.version="$VERSION"
# The first process of a container ignores SIGTERM unless it handles it, which NeoCloud does not. So `tini` is first, and passes it on.
# `ca-certificates` has the roots that NeoCloud checks GitHub with when it fetches a release.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates tini \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/neocloud /usr/local/bin/neocloud
USER 65532:65532
# Also shows that all shared libraries are there.
RUN test -n "$REVISION" && test "$(neocloud --version)" = "neocloud $VERSION"
ENV NEOCLOUD_LISTEN=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/neocloud"]
CMD ["serve"]
