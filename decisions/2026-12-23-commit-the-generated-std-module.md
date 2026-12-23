# Commit the generated std module

Date: 2026-12-23

## Status

Accepted

## Context

The bindings and types of std can be made in each build, or once and committed. Making them needs Rust's own sources, an unstable switch, 1.3 GB of
memory, and 17 to 52 seconds, for a result that only changes with the compiler or the bindgen.

CPython commits its generated source, and [CI fails when it differs](https://github.com/python/cpython/blob/main/.github/workflows/build.yml). So does
[Go](https://github.com/golang/go/blob/master/src/go/types/generate_test.go). Lute generates in its build, and needs an older Lute to build Lute. All
six consultants said to commit.

## Decision

The bindings, the Luau types and the report of std are committed, and marked as generated. CI makes them again and fails when one byte differs. They are
a crate of their own on `luau-vm`, so that `neoc` and any later host can include it.

One set serves all platforms: what exists on only some of them is marked so in the source, as in std. CI checks it for each platform that `neoc` runs
on.

## Consequences

- Building `neoc` needs only the ordinary compiler.
- A change of a rule shows in the review as what it does to scripts.
- About 0.5 MB of generated Rust in the repository, and the types. A new Rust version changes much of it at once.
- Whoever changes the bindgen, or the Rust version, must generate again.
- This is about std, which comes with `neoc`. Other crates come as [packages](2026-12-23-install-modules-as-packages.md).
