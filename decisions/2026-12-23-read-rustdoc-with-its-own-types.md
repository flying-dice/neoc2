# Read rustdoc's JSON with its own types

Date: 2026-12-23

## Status

Proposed

## Context

The bindgen [reads rustdoc's JSON](2026-12-23-generate-modules-from-rustdoc.md), whose format has a version that changes with the compiler. Rust 1.100.0
writes version 61.

| Way to read it | Good | Bad |
|---|---|---|
| [`rustdoc-types`](https://github.com/rust-lang/rustdoc-types), from the Rust project | the compiler's own types, published for each version | brings `serde` |
| [`public-api`](https://github.com/cargo-public-api/cargo-public-api), built on it | already lists public items | as text for people; types and bounds are gone |
| a parser of our own | only the fields we use | fields we forget are missed in silence |

cargo-semver-checks and cargo-public-api both read it with `rustdoc-types`.

## Decision

`rustdoc-types`, in the version whose format is that of our compiler, with `serde_json`. A file of another version is refused, and the error names both.

`serde_json` stops where JSON is nested more than 128 levels deep, and a generic type in another one needs six of them. So
`disable_recursion_limit()` turns that off, and `serde_stacker` gives the reader more stack when it needs it, as `serde_json` advises. What comes
after the reading has only the usual stack, so a file with more than 512 levels is refused. `typenum` needs 390.

Following re-exports, `*` included, is our own code, since scripts need the other paths of an item too, and one crate's file only names what comes
from another. What is inside a module is found under one path of that.

## Consequences

- A new kind of item in Rust stops our build until a rule covers it, instead of being left out.
- A new Rust version needs the matching `rustdoc-types` in the same change.
- All of them are dependencies of the build tool only. `neoc` and `luau-vm` do not get them.
