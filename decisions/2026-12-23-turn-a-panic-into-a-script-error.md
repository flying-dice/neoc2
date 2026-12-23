# Turn a panic into a script error

Date: 2026-12-23

## Status

Accepted

## Context

A panic is a bug in a Rust function. The core prints it and ends the program: the smallest safe choice. With whole crates bound, one bad index in any
of them would end a server.

[Go's templates](https://github.com/golang/go/blob/master/src/text/template/funcs.go), [PyO3](https://github.com/PyO3/pyo3/blob/main/src/impl_/trampoline.rs)
and [Luau, for C++ exceptions](https://github.com/luau-lang/luau/blob/master/VM/src/ldo.cpp) turn it into an error.
[napi-rs](https://github.com/napi-rs/napi-rs/blob/main/crates/backend/src/codegen/fn.rs) can. [Deno's program](https://github.com/denoland/deno/blob/main/cli/lib.rs) exits.

## Decision

In a typed function, a panic becomes an ordinary script error that names the function. `pcall` catches it like any other. In the low-level layer, a panic
still ends the program.

What it means for a script is in [the feature](../requirements/features/007-offer-ordinary-rust-functions.feature).

## Consequences

- A bug in one crate no longer takes every script with it.
- What the crate was changing may be left half done.
- A Luau error must never pass through `catch_unwind`, which would end the process. Converting arguments before it and raising after it should prevent that.
  Not tested yet.
- It must not make a call slower. Not measured yet.
