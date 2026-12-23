# Make typed functions with traits

Date: 2026-12-23

## Status

Proposed

## Context

[Typed functions](2026-12-23-offer-rust-through-typed-functions.md) need code between a script and an ordinary Rust function. Others make it in two ways:

- A macro on each function: [PyO3](https://pyo3.rs/), [napi-rs](https://napi.rs/) and [Deno's `op2`](https://docs.rs/deno_ops). It sees names and
  attributes, but needs a crate of its own and a mark on every function.
- A trait that Rust implements for every function of a shape: [axum's handlers](https://docs.rs/axum/latest/axum/handler/trait.Handler.html) and
  [Bevy's systems](https://docs.rs/bevy_ecs/latest/bevy_ecs/system/trait.SystemParamFunction.html). Any function works as it is, also one from another crate.

A `&str` argument must not outlive the call. PyO3's and napi-rs's macros see the lifetime. Bevy asks for a function that works for every lifetime.

## Decision

Traits, with Bevy's rule for lifetimes. `Vm::offer` takes the function. It is safe code on top of the low-level layer, so generated code needs no `unsafe`.

The traits stay private: a new type is one `impl` in `luau-vm`. An error says its code through the public trait `ErrorCode`.

An `Err` becomes a table with `code` and `message`. As text it shows the place too, as Luau's own errors do.

## Consequences

- No macro crate, and no new dependency.
- A function that returns a borrowed text does not compile. A closure that returns a `String` does it, for the cost of a copy.
- An error type from another crate needs a wrapper with an `ErrorCode`.
- The compiler names a wrong result type, but for a wrong argument type it only lists what is possible.
- A script that joins an error with `..` fails, as with any table. `tostring` and `{}` in a text work.
