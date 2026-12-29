# What it takes to build, test and measure neoc. CI builds on the same base image, so its instruction counts hold here too.
FROM rust:1.100.0-bookworm

# The container's capability PERFMON reaches a user other than root only through a program file that carries it too, so perf gets it.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends heaptrack libcap2-bin linux-perf postgresql strace time valgrind \
    && setcap cap_perfmon=ep /usr/bin/perf \
    && rm -rf /var/lib/apt/lists/*

# The language server for Luau, with which the features ask what an editor gets.
COPY install-luau-lsp.sh /tmp/
RUN sh /tmp/install-luau-lsp.sh && rm /tmp/install-luau-lsp.sh

# No sudo: what neoc needs belongs in this file.
RUN useradd --create-home --shell /bin/bash dev
# The files come from the computer, so on Windows they are not dev's, and Git would refuse them.
RUN git config --system safe.directory '*'
