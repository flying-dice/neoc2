# Keep a script on one thread, and parallel work in Rust

Date: 2026-12-26

## Status

Accepted by the owner for 0.0.1, in the words below. The consequences are ours.

For 0.0.1, settles what [Be Lute's runtime](2026-12-26-be-lutes-runtime-extended-by-rust.md) leaves open about Rust's threads. After 0.0.1 other models are compared, in milestone M4.

## Context

A script should be able to use all cores. Luau runs one VM on one thread at a time, and bindgen refuses `std::thread::spawn`. We had asked the owner whether 0.0.1 could keep Luau on one thread,
with the parallel work inside Rust crates: a crate can use as many threads as it likes, and the script sees a function that returns a result.

> Yes that's a good model for 0.0.1 I still want the pitches after we stabilise a model we can put it into m4 in GitLab

And on `thread::spawn`:

> We don't have to recommend it and we can provide specific other APIs but if someone did want rust spawn thread I do want a working model

## Decision

- **In 0.0.1 a script runs on one thread.** Its tasks are those of Lute's `task`, and take turns.
- **Parallel work is in Rust.** An `async` function can give work to threads of its own and await the result, for example from a channel. The script's other tasks go on meanwhile.
- **For Luau code on more cores there is Lute's `vm.create`**, which copies what goes in and out.
- **`thread::spawn` is postponed, not ruled out.** Scripts do not get it in 0.0.1. A working model for it is due in M4, although we may recommend something else.

## Consequences

- The threads of a crate cannot call a Luau function. A filter written in Luau has to run on the script's thread.
- A function that is not `async` holds up all tasks of its script until it returns, whatever it does on other threads. So does an `async` one that blocks instead of awaiting, as with `join()` or `thread::scope`, because it runs on the script's thread.
- We tried an `async` function that knows nothing of `neoc` or tokio, and counts primes on four threads of its own for a second. Another task had its turn every 5 ms meanwhile, and never waited over 8 ms.
- A program that hosts the VM offers such a function with `Vm::offer_async`. Bindgen offers the public `async fn`s of a crate in the same way, and those of the crate `lute` are what `process.run` and `io.read` wait with. The standard library has none.
  Each call of a native module of a package still holds up the script. Functions of native modules that do not hold it up follow before 0.0.1.
- We add nothing to what scripts see, so there is nothing of ours that `thread::spawn` would have to fit in with later.
