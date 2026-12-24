# Run every script as native code

Date: 2026-12-24

## Status

Proposed

## Context

Calculations and calls are where neoc is furthest behind Node.js. The time goes into Luau's interpreter, and neoc adds nothing to it. Luau comes with a
generator of native code. Its command line can compile everything before it runs, or only functions that turn out to be busy.

[We measured both](../.journal/2026-12-24-where-method-calls-lose-to-nodejs.md). Luau looks for busy functions when it collects garbage, so a loop that
allocates nothing stays in the interpreter for good.

## Decision

`luau-vm` compiles each script to native code before it runs, for every host. A host can turn this off, and `neoc` does so
with `--no-native`. Where Luau cannot make native code, on an x86-64 processor without AVX for example, the interpreter runs the script as before.

We leave Luau's new inliner off. With native code it gains nothing yet.

## Consequences

- Scripts need no change, and errors still say in which line they happened.
- A script pays for compiling all of it, also for what it hardly uses: about 4 ms for 1,000 lines on an Apple M5. `--no-native` is for when that
  matters. For large programs, compiling only busy functions may become the better choice.
- The program grows by about 0.7 MB.
- A host can still stop a script. Native code asks the same callback as the interpreter, in loops and calls.
- neoc makes memory executable while it runs. A system that forbids this, or a signed macOS program without the permission for it, needs a test of its
  own before we ship there.
