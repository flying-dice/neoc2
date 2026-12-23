# Let use of an object end its loans

Date: 2026-12-23

## Status

Proposed

## Context

A Rust value such as a map becomes an object for the script. An iterator borrows from the map, and Rust forbids changing the map as long as the
iterator is used. Rust checks that when it compiles. A script has to be checked while it runs. Below, such a borrow is
a **loan**: from the moment an object lends something until that ends.

Refusing the change is the obvious answer, and [starlark-go](https://github.com/google/starlark-go/blob/master/starlark/hashtable.go) gives it. But a
script that leaves a loop with `break` keeps the iterator until Luau collects it, so a later `insert` would fail, or not, depending on the collector.

Python's `dict` and [Bun's SQLite](https://github.com/oven-sh/bun/blob/main/docs/runtime/sqlite.mdx) allow the change, and the loop fails at its next
step.

## Decision

An object owns its Rust value. What borrows from it is an object too, and keeps it alive. Rust counts that itself, because Luau frees objects in any
order.

- **Using an object ends the loans that Rust would not allow beside that use.** Changing a map ends its iterators; reading it ends what was lent for
  changing. The next use of what ended is an error that names the call that ended it.
- While a Rust function is using an object, a use that conflicts is an error at once. That covers one object passed twice, and a callback that reaches
  back.
- Passing an object by value uses it up, unless Rust copies its type, as it does a `Duration`. `std.mem.drop(file)` closes a file at once. Otherwise
  Luau's collector does it, at some point.
- What Rust lends for changing is a place to read and write, never a copy.

The generated source keeps Rust's lifetimes, so rustc decides what borrows. All `unsafe` is in `luau-vm`.

## Consequences

- The error comes from the loop, not from the line that changed the map. That is why it names the call.
- Replacing the value of a key also ends the loop, as in Rust. Python allows that.
- Each object that can lend keeps a list of its loans. That costs memory, and a little time for each use.
- Luau does not see the memory that Rust holds for an object. A large map may stay longer than it should.
- Deno [took back](https://github.com/denoland/deno_core/pull/793) arguments that Rust may change, since one object passed twice was unsound. This is
  the code to review hardest.
