# Offer Rust through typed functions

Date: 2026-12-23

## Status

Proposed

## Context

The core gives a function a handle, from which it reads arguments one by one. An error is raised from inside the function. The signature is hidden in
the body, and Rust crates fail with `Result`.

All six consultants advised typed functions. PyO3, napi-rs and Deno's `op2` make the glue from the Rust signature.

The old neoc chose otherwise for errors: only wrong usage raised one, and what can fail in normal use returned `nil, err`. Most of the consultants'
languages raise errors as exceptions; Go returns them.

## Decision

Typed functions become the main way to offer Rust. Arguments are converted before the function runs. An `Err` becomes the script's error after it has
returned, with a message and a code. The handle stays as the low-level layer.

What it means for a script is in [the feature](../requirements/features/007-offer-ordinary-rust-functions.feature).

## Consequences

- Bindings and Luau types can be made from the same signature.
- Scripts can act on the code of an error, and need not match its text.
- It must cost no more than the handle does.
- An `i64` or `u64` must keep every digit, as the feature asks. How is still open: this Luau has no 64-bit integers.
