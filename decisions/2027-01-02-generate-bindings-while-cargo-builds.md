# Generate bindings while cargo builds

Date: 2027-01-02

## Status

Accepted, for issue #80.

## Context

To offer a whole crate to scripts, a developer had to check out this repository, install `module-bindgen` and its driver with the right Rust version,
run it, and commit what it wrote. The owner wants a normal Rust project instead, whose dependencies bring the tooling, and cargo commands only. Nothing
goes to crates.io for now.

The driver [links rustc](2026-12-24-ask-rustc-what-a-crate-offers.md), so it has to be built by the rustc that it is used with.

| Way | Good | Bad |
|---|---|---|
| A command `neoc bindgen` with the driver in it | needs no `rustc-dev` | a second tool, and `neoc` grows by 2 MB for everyone |
| A build script that links the driver | one program | each project needs `#![feature(rustc_private)]` and `RUSTC_BOOTSTRAP`, or it does not link |
| **A build script that has cargo build the driver** | the project has one plain line, and stays on stable Rust | builds the driver once for each project |

## Decision

- **`neoc-build` is a build dependency**, and `neoc_build::bind("std")` in `build.rs` does all of it. It does not link rustc.
- **It builds `module-bindgen` from its own checkout**, which cargo has because the dependency comes from git, with our `Cargo.lock`. So generator and
  `neoc-module` are always of one commit. `bind` refuses a `neoc-module` of another one.
- **It plans a package that it writes into `OUT_DIR`**, a copy of the project's `Cargo.toml` with the same sources, systems, features, patches, profile and
  `Cargo.lock`, so cargo chooses the same crates with the same features. We first wrote each crate into it by its folder, and cargo then had some of them twice.
  The project itself cannot be planned: its build waits for the bindings. Nothing is linked there, so Luau's C++ is not compiled.
- **The project pins Rust in `rust-toolchain.toml`**, and rustup installs the components. `bind` says so if they are missing.

## Consequences

- The first build of `std` took 2 minutes on a clean machine with 5 processors, and another one without changes 1 second. The `target` folder had 740 MB.
- From crates.io, a dependency has no checkout around it. Publishing there needs the generator and `luau-vm` as crates of their own.
- The bindings are for the system that is built for. One types file for a package with several systems is still to come.
- The first build of a project needs the network, also if the project has its crates in a folder (`cargo vendor`): the generator has crates of its own.
- The plan has `luau-vm` beside the crates of the project, so cargo turns on what that needs of `tokio` there. The feature `async` of `neoc-module` turns on the same, so
  both have one `tokio`. A build of `luau-vm` of its own would not have this, but then types of `neoc-module` in a crate would be others than those that it knows.
