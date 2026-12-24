# Take the code of an error from its kind

Date: 2026-12-23

## Status

Accepted

## Context

An error from Rust has [a code](2026-12-23-offer-rust-through-typed-functions.md), so that scripts need not match its text. Rust has no such thing. Of
the errors in std, only `io::Error` and `ParseIntError` have a method `kind()`, which gives a name such as `NotFound`.

## Decision

For generated bindings, the code is what `kind()` returns, if the error has that method, it takes nothing, and it returns a name. Otherwise it is the
name of the error's type. Both are written as in `not_found` and `parse_float_error`. The rule looks at the method, not at the crate or the type.

## Consequences

- `std.fs.read_to_string("missing.txt")` fails with the code `not_found` on every system, while the message differs.
- For most errors the code only says which type failed.
- Only the error itself shows whether its `kind()` is a name, so the generated source has to look.
- A new Rust version can add a `kind()`, or a kind. That changes codes, and shows in the generated source.
