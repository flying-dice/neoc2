# Ask cargo for its build plan

Date: 2026-12-24

## Status

Accepted

## Context

`module-bindgen` has to know which crates a package uses, the names it has for them, and where their compiled files are. The files come from the
messages of `cargo build`. The names came from `cargo metadata`, which is about the whole workspace, and `cargo tree`, which says what the package
turns on, but has no package IDs. So we matched them by name and version, and could mix up two crates that share both.

[Five experts](../.journal/2026-12-24-which-crates-a-package-uses.md) looked at three ways:

| Way | Good | Bad |
|---|---|---|
| cargo's build plan, `--unit-graph` | full package IDs and names, for what is turned on; builds nothing | not stable, and has no files |
| cargo calls our program, as it does for Clippy | names and files from one build | not if a build script fails; a library has no program |
| compare the source in the tree too | small, and only stable commands | the tree and the metadata name a private registry differently |

[analyzer]: https://github.com/rust-lang/rust-analyzer/blob/master/crates/project-model/src/cargo_workspace.rs

## Decision

The names come from cargo's build plan, the files from the messages of the build, and both are joined by the package ID, not by name and version.
Cargo builds a package a second time, for the host, if a build script or a macro uses it too. In the plan, only what is for the target has a
platform. The messages do not say it, but the folder does: what is for the target lies in one with the name of the system, such as
`target/x86_64-pc-windows-msvc/debug/deps`. So we always name the target, and have cargo use one folder, also if its settings name another one for
the results.

Cargo also says which rustc its settings name.

## Consequences

- The plan is not stable, so a new Rust version can change it. We refuse a format that we do not know.
- For the plan and for `cargo rustc --print`, which build nothing, we set `__CARGO_TEST_CHANNEL_OVERRIDE_DO_NOT_USE_THIS=nightly`. Cargo has it for
  its own tests, and its name warns against other uses, so a new version can lack it. We take it because [rust-analyzer][analyzer] does too, and
  because it only makes cargo a nightly one. `RUSTC_BOOTSTRAP` would reach rustc as well, which then has more `cfg`s for a system than in the build,
  such as `target_thread_local`, and the plan could have other crates.
- As a nightly one, cargo also obeys unstable settings, which the build ignores. For `feature-unification` we prevent that, because the plan
  would name crates that the package does not turn on. The build goes first, so that no such setting chooses the versions in `Cargo.lock`. We do not
  prevent others, such as `build-std`, with which there can be no report.
- Our library stays one call from an ordinary process, which is how other crates use it.
