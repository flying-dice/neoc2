# Generate modules from rustdoc

Date: 2026-12-23

## Status

Superseded by [Ask rustc what a crate offers](2026-12-24-ask-rustc-what-a-crate-offers.md)

## Context

std has thousands of public functions. Lute binds each native function by hand, and what scripts can reach grows only as fast as someone writes.
[Yaegi](https://github.com/traefik/yaegi), which offers Go's library to scripts, generates its bindings, but [leaves out generics without a
word](https://github.com/traefik/yaegi/issues/1704).

Rustdoc can write what it knows about a crate as JSON. We tried it on std with Rust 1.100.0, and [it says what a decision
needs](../.journal/2026-12-23-std-from-rustdoc.md): what is unsafe, unstable, for one platform or one kind of processor, and every type and bound.

## Decision

The bindgen reads rustdoc's JSON, made by the compiler that builds the module and from the sources that belong to it. For each public item:

1. General rules offer it, or refuse it with a reason. None of them names a crate or a type. Only what becomes a Luau value of its own is a fixed
   list: numbers, 64-bit integers, booleans, texts and paths, `Option` and `Result`.
2. Where Rust lets the caller choose a type, rustc says which of the types that Luau has fit.
3. rustc checks the generated source. Each error points at the item it belongs to, which is then refused with rustc's reason.
4. The module must also build: some errors only come then. A compiler that fails without naming an item stops everything.

Every crate goes the same way: std, somebody else's, or the developer's own.

## Consequences

- JSON needs `RUSTC_BOOTSTRAP=1`, since it is an unstable format. A new compiler can mean work on the reader. Only the bindgen's own run uses that
  switch.
- "It compiles" does not mean "it is useful". `std.process.exit` ends the program: right for a command line, wrong for a server, which will have to
  refuse it. A call that waits holds up the script.
- When Rust cannot get the memory it asks for, it ends the program, and that is not a panic. A script can cause it, with a list made for 2^50 values.
  Stable Rust offers no way to catch it, so this needs an answer of its own.
- Rules find gaps in std that no script asked for. That is work before the first user has it.
