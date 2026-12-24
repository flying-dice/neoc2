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

The traits stay private: a new type is one `impl` for each direction, in `luau-vm`. An error says its code through the public trait `ErrorCode`.

An `Err` becomes a table with `code` and `message`. As text it shows the place too, as Luau's own errors do.

## Consequences

- No macro crate. The one new dependency is [heck](https://docs.rs/heck), for the codes of errors. It has none itself.
- A result can borrow from an argument, as in `str::trim`, but not in a closure: Rust does not see there what it borrows from.
- A text that is always there, a `&'static str`, needs a function around it that returns a `String`.
- An error type from another crate cannot get an `ErrorCode`, so a function around it, written by hand or generated, wraps the error in a
  `luau_vm::Coded`.
- The compiler lists what is possible, but does not say which type is wrong.
- The code that reads arguments is made again for each function, not once for each signature.
- A script that joins an error with `..` fails, as with any table. `tostring` and `{}` in a text work.
