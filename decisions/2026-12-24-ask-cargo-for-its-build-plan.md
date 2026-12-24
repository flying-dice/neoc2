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

## Decision

The names come from cargo's build plan, the files from the messages of the build, and both are joined by the package ID, not by name and version.
Cargo builds a package a second time if a build script uses it too. The messages do not say which one is which, but the folder does. For that, we
have cargo use one folder, also if its settings name another one for the results.

Cargo also says which rustc its settings name.

## Consequences

- The plan is not stable, so a new Rust version can change it. We refuse a format that we do not know.
- `RUSTC_BOOTSTRAP` is set for the questions that build nothing, and never for the build.
- With `RUSTC_BOOTSTRAP`, cargo also obeys unstable settings, which the build ignores. For `feature-unification` we prevent that, because the plan
  would name crates that the package does not turn on. We do not for others, such as `build-std` and `lockfile-path`, with which there can be no
  report.
- With it, rustc also has more `cfg`s, such as `target_thread_local`. So we tell cargo to start rustc as the build does. If a package has
  `RUSTC_BOOTSTRAP` as a text in the `[env]` of its settings, cargo refuses that. It must be a table there, as in ours.
- Our library stays one call from an ordinary process, which is how other crates use it.
