# Build native modules with cargo

Date: 2027-01-02

## Status

Proposed

## Context

To make a native module, an author installs `module-bindgen`, runs it, commits what it writes, and builds that. Or they write the library with `neoc-module`, and its `native.luau` by hand. The
owner wants it as with napi-rs: a Rust project that is configured for `neoc`, and a build. It must work for whole crates that exist already, such as `std`, must build for other systems,
and must not need a separate program.

A macro only sees the text that it is given. It cannot list what is in another crate.

| Way | For | Against |
|---|---|---|
| A command, such as `cargo neoc build` or `neoc package build` | It can do anything after linking. We tried it first. | One more program to install, which the owner does not want. To read types from the library, it must run that, which fails for another system. |
| **A build script and an attribute** | Cargo alone does it, for every target. | No build script runs after linking, so the name of the library and the types need a way around. |
| Only macros | The least to set up. | No whole crates. |
| rustdoc's JSON in place of rustc's libraries | No `rustc-dev`. | [We had that](2026-12-24-ask-rustc-what-a-crate-offers.md), and its rules for names and traits were often wrong. |

## Decision

- **A build script prepares, and an attribute on a module offers its public functions.** The attribute writes the types while rustc expands it.
- **`export` in `Cargo.toml` names a whole crate.** The build script runs the bindgen for it, out of sight, in a package of its own. What a crate offers is still rustc's answer.
- **The same attribute adds to an exported crate**, with `impl` blocks for its types. What the author writes wins. So a gap in the bindgen is no dead end.
- **The native interface does not change**, and neither does how `neoc` loads a module.

[The target](../requirements/CARGO-NATIVE-MODULES.md) says how that looks to an author. [A prototype](../prototypes/cargo-native-modules/README.md) shows that it works, and its bugs.

## Consequences

- This adds a macro crate, which [typed functions](2026-12-23-make-typed-functions-with-traits.md) avoided. The traits still decide what a function can be. The attribute is there for names, documentation and types.
- The attribute knows a type only by its name, so it refuses an alias. Asking the traits for the types would need the library to run.
- An exported crate still needs the pinned Rust with `rustc-dev`, and a first build of minutes. A library without one needs only stable Rust.
- The generated source is not committed, so a new version of the exported crate can change what scripts get without a diff. [Committing it](2026-12-23-commit-the-generated-std-module.md) is still right for neoc-std.
- `module-bindgen` stays as a program for who wants its report, the bindings for `luau-vm`, or one module for several systems.
