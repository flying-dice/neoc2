# What it takes to build, test and measure neoc. CI builds on the same base image, so its instruction counts hold here too.
FROM rust:1.100.0-bookworm

# The container's capability PERFMON reaches a user other than root only through a program file that carries it too, so perf gets it.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends heaptrack libcap2-bin linux-perf openssh-server strace time valgrind \
    && setcap cap_perfmon=ep /usr/bin/perf \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /run/sshd
COPY --from=registry.gitlab.com/gitlab-org/cli:v1.141.0 /usr/bin/glab /usr/local/bin/glab

# Every sign-in lives in ~/.logins, a volume that outlives the container. No sudo: what neoc needs belongs in this file.
RUN useradd --create-home --shell /bin/bash dev && install -d -o dev -g dev -m 700 /home/dev/.logins
ENV CLAUDE_CONFIG_DIR=/home/dev/.logins/claude CODEX_HOME=/home/dev/.logins/codex GLAB_CONFIG_DIR=/home/dev/.logins/glab \
    GIT_CONFIG_GLOBAL=/home/dev/.logins/gitconfig
# The clone comes from the host, so on Windows it is not dev's, and Git would refuse it.
# A clone made with GitLab's SSH address is sent to HTTPS, where glab signs in.
RUN git config --system safe.directory '*' \
    && git config --system url.https://gitlab.beluga-sirius.ts.net/.insteadOf git@gitlab.beluga-sirius.ts.net: \
    && git config --system credential.https://gitlab.beluga-sirius.ts.net.helper '!glab auth git-credential'

# For apps that reach the container over SSH. Nothing listens: they start sshd through `docker exec`. It gives a session the variables of
# /etc/environment, not ENV's, so name each new one here too.
RUN printf 'AuthorizedKeysFile /home/dev/.logins/authorized_keys\nPasswordAuthentication no\n' >/etc/ssh/sshd_config.d/neoc.conf \
    && env | grep -E '^(PATH|RUSTUP_HOME|CARGO_HOME|RUST_VERSION|CLAUDE_CONFIG_DIR|CODEX_HOME|GLAB_CONFIG_DIR|GIT_CONFIG_GLOBAL)=' >/etc/environment
