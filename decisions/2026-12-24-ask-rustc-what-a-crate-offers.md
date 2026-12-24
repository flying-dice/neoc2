# Ask rustc what a crate offers

Date: 2026-12-24

## Status

Proposed. Once accepted, it supersedes [Generate modules from rustdoc](2026-12-23-generate-modules-from-rustdoc.md).

## Context

The bindgen has to know which public names a crate has, which types its functions take, and whether `luau-vm` can call them. rustc knows all of that.
We first read rustdoc's JSON, as decided. That does not say where a `pub use` leads, nor whether a trait holds, so our own rules worked it out.
2,848 lines later, [reviews still found](../.journal/2026-12-24-the-panel-about-the-bindgen.md) crates for which they were wrong.

| Way | Good | Bad |
|---|---|---|
| rustc's own libraries | names, types, traits and documentation, all resolved | not stable: a new Rust version can need a repair |
| rustdoc's JSON | its format changes less often | leaves names and traits to us |
| [a library on top of the JSON][adapter] | follows `pub use` | [not into other crates][issue], which std needs |
| rustc's help texts, which propose paths to import | come from the compiler | text for people, and one path for each item |

Clippy and Miri link rustc's libraries. So does [Crubit][crubit], which makes C++ bindings for Rust crates. On stable Rust it does what we do: the
component `rustc-dev`, and `RUSTC_BOOTSTRAP`.

[adapter]: https://github.com/obi1kenobi/trustfall-rustdoc-adapter
[issue]: https://github.com/obi1kenobi/cargo-semver-checks/issues/638
[crubit]: https://github.com/google/crubit/blob/main/docs/overview/build_systems.md

## Decision

The library `module_bindgen` links rustc's libraries. It reads the names that rustc has resolved, and asks rustc's trait solver whether the traits of
`luau-vm` hold. Then rustc builds every binding, and only what it accepts is offered. What rustc knows, we do not work out again.

There are two programs, as in [the projects that have linked rustc for years](../.journal/2026-12-24-how-others-link-rustc.md): `module-bindgen`, a
front end on stable Rust that does not link rustc, starts `module-bindgen-driver`, which uses the library. Where the compiled crates are, cargo says.
We do not search its folders, and only rely on their layout
[to tell a crate for the target from one for the host](2026-12-24-ask-cargo-for-its-build-plan.md).

These decisions stay ours, because rustc has no answer to them:

- `f64` and `&str` are tried where the caller chooses a type
- the best path: a usable one, then the shortest
- what is `#[doc(hidden)]` is left out. An `extern crate` or a function in an `extern` block is not available, because it can be hidden without a
  trace
- a name in a Luau table belongs to one item
- [the code of an error](2026-12-23-take-the-code-of-an-error-from-its-kind.md)
- which names Luau does not take after a dot

Every crate goes the same way: std, somebody else's, or the developer's own.

## Consequences

- The version in `rust-toolchain.toml` is the only one that works. We bring in a new one by hand. It can need a repair, and the reports in the tests
  show what it changed.
- Nightly already uses [a new trait solver](https://github.com/rust-lang/compiler-team/issues/1014), so a later version can bring it. Rust 1.100 has
  it behind a flag. With it, we offer the same functions of std, core and alloc, and seven items of std get another reason.
- The bound crate and `luau-vm` must be built by that version.
- Everyone who builds the workspace downloads `rustc-dev`: 122 MB on Linux, 142 MB on Windows.
- `RUSTC_BOOTSTRAP` names the crates that may use what is unstable. All others stay on stable Rust.
- The documentation for the Luau types will come from rustc too. We tried it: `rustc_resolve::rustdoc` joins and unindents the text, and
  `doc_link_resolutions`, which panics for a module without links, says where a link leads. For a link to a method, such as ``[`File::open`]``, it
  only knows `File`.
- What [the decision before this one](2026-12-23-generate-modules-from-rustdoc.md) says about functions that end the program, wait, or ask for too
  much memory is still true.
