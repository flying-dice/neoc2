# Let native modules only describe themselves

Date: 2026-12-25

## Status

Proposed

## Context

[Packages](2026-12-25-lock-packages-and-name-them-in-luaurc.md) can bring a native module, so that script authors need no compiler. It is built once
and used by many versions of `neoc`, each with its own Rust and Luau. Neither of those promises that code built apart fits together, so a module that
used them directly would need a build for each `neoc`.

[The consultants](../.journal/2026-12-25-consult-packages.md)
want four things written down before anyone builds a module: which version it needs, which thread calls it, how long a text lives, and what is
kept for each VM.

[The old neoc](../.journal/2026-12-25-compare-packages-with-the-old-neoc.md) built modules against its own mlua, so each fitted one version of `neoc`. They
could hand over objects with methods, such as an open database, and streams that wait. Modules here should get to do the same.

Two ways are common. Python and Node.js let a module call the program, through a large set of C functions that can never change. Deno and Bun
call functions of a C library, and the script says what they take, where a mistake ends the process.

## Decision

- **A module only describes its functions, and never calls `neoc` or Luau.** Its library has one symbol, `neoc_module_v1`, which leads to a table of
  names, kinds of arguments, a kind of result, and C functions. [`interface.rs`](../crates/neoc-module/src/interface.rs) is all of it.
- **`neoc` checks the arguments** by these kinds, before the call. So a script gets the same errors as for a function of `neoc` itself.
- **Texts are borrowed for one call.** What a result needs in memory belongs to the module, which gives a function to free it.
- **A module can name types of objects,** each with its methods and a destructor. A script holds such an object as one of `neoc`'s own: it has the type's
  name, `neoc` refuses one that is in use, gone or of another type, and Luau's collector drops it. A script that passes it to another function lends it, or
  gives it away if the function asks for that.
- **An error or a panic is a result too.** Nothing unwinds from one side to the other.
- **`neoc` may call on any thread, and on several at once,** and never unloads a library. The module has nothing for each VM.
- **Only kinds of values are added.** `neoc` refuses a module with a kind that it does not know. Any other change gets a new symbol, and `neoc` keeps the old one.
- **Rust authors use the crate `neoc-module`,** which takes ordinary functions as `Vm::offer` does. The interface is plain C, so other languages can follow it.
- **`native.luau` stands for the library.** `require` finds it as any file, and Luau's checker reads its types. `neoc` loads the library next to it instead.
- **Loading a library needs the [permission](2026-12-25-refuse-what-a-script-was-not-allowed.md) `all`,** which `neoc` checks before it opens the file, because opening it already runs its code. No smaller
  permission can hold compiled code back.
- **A package cannot have a library among its files.** `neoc install` says that a package has native code only if its release declares it.

## Consequences

- A new version of `neoc`, Rust or Luau needs no new build of a module.
- A call takes about 150 instructions more than one of `neoc`'s own functions, and loading a library about 80,000, once.
- `neoc` is about 25 KB larger, and a script without a native module starts with 0.1% more instructions.
- Plain data and objects go from one to the other. Functions that wait need the event loop, and callbacks a new symbol.
- `neoc` cannot see how much memory the objects of a module have, so many small objects with much behind them are dropped later than they should be.
- A module cannot keep something for one VM. What it keeps is there for all of them, and it must be ready for several threads.
- Nobody checks what a module says about itself. A wrong pointer ends `neoc`, and one that was allowed can do whatever the user can.
- `neoc-module` is not published. Until then, authors outside of this group cannot use it.
