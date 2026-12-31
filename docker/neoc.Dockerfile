# The program `neoc` alone, without any package. From the top of the repository, with its submodule:
#   docker build -f docker/neoc.Dockerfile --build-arg REVISION=COMMIT --build-arg VERSION=0.0.1 .
# To run a script: docker run --rm -v ./scripts:/work:ro IMAGE main.luau ARGUMENT

FROM rust:1.100.0-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 AS build
WORKDIR /src
# Without rust-toolchain.toml, for which rustup would install components and targets that only tests need.
COPY . .
# `neoc install` is in it too. Only other hosts need the program `neoc-install`.
RUN cargo build --locked --release -p neoc-cli --bin neoc

# It has libstdc++6 already, which its `apt` needs too.
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
ARG REVISION
ARG VERSION
LABEL org.opencontainers.image.source="https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2" \
      org.opencontainers.image.revision="$REVISION" \
      org.opencontainers.image.version="$VERSION"
# `neoc install` checks HTTPS with the certificates of the system.
# The first process of a container ignores Ctrl-C and SIGTERM unless it handles them, which neoc does not. So `tini` is first, and passes them on.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates tini \
    && rm -rf /var/lib/apt/lists/* \
    && install --directory --owner=65532 --group=65532 /home/neoc /work
COPY --from=build /src/target/release/neoc /usr/local/bin/neoc
ENV HOME=/home/neoc
USER 65532:65532
WORKDIR /work
# Also shows that all shared libraries are there.
RUN test -n "$REVISION" && test "$(neoc --version)" = "neoc $VERSION"
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/neoc"]
