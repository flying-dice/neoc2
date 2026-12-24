# Take the code of an error from its kind

Date: 2026-12-23

## Status

Accepted

## Context

An error from Rust has [a code](2026-12-23-offer-rust-through-typed-functions.md), so that scripts need not match its text. Rust has no such thing. Of
the errors in std, only `io::Error` and `ParseIntError` have a method `kind()`, which gives a name such as `NotFound`.

## Decision

For generated bindings, the code is the name that `{:?}` prints for what `kind()` returns, if a binding can call that method without arguments and
print the result, which needs `Debug`. Otherwise it is the name of the error's type, or just `error` if that has none, as with an `impl Error`. Both
are written as in `not_found` and `parse_float_error`. The rule looks at the method, not at the crate or the type.

[heck](https://docs.rs/heck) writes them so, as it does for clap. `E2BIG` becomes `e2big`, and a `_` at the start or the end is left out.

A name has letters, digits and `_`, and its code begins with a letter. It stands alone, or before `(` or `{`. Quotes around it are left out
first. So `Broken`, `"Broken"` and `Broken(3)` all give `broken`. A number and a sentence are none, such as the `something is broken` that
`Words::Broken` in [the bindgen's sample](../crates/module-bindgen/tests/sample/signatures.rs) prints. `Some`, `None`, `Ok`, `Err`, `true` and `false`
do not count either, because they do not say what went wrong.

## Consequences

- `std.fs.read_to_string("missing.txt")` fails with the code `not_found` on every system, while the message differs.
- For most errors the code only says which type failed.
- Only the error itself shows whether its `kind()` is a name, so the generated source has to look.
- If a crate prints one name for two kinds, they have one code. That is the crate's choice.
- A new Rust version can add a `kind()`, or a kind. That changes codes, and shows in the generated source.
