# Let native modules only describe themselves

Date: 2026-12-25

## Status

Accepted by the owner on 2026-12-28: "Yes fine".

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

At the owner's request, [a panel of experts](../.debates/2026-12-25-native-modules.md) argued both sides and decided what is here.

## Decision

- **A module only describes its functions, and never calls `neoc` or Luau.** Its library has one symbol, `neoc_module_v1`, which leads to a table of
  names, kinds of arguments, a kind of result, and C functions. [`interface.rs`](../crates/neoc-module/src/interface.rs) is all of it.
- **`neoc` checks the arguments** by these kinds, before the call. So a script gets the same errors as for a function of `neoc` itself.
- **Arguments that are texts are borrowed for one call.** A result can point into them, because they stay until `neoc` has read it. Or it points to memory of the module, which then
  gives a function to free that, and `neoc` calls it afterwards.
- **Tables and optional values are one kind, plain data:** nothing, booleans, numbers, texts, bytes, lists, and maps with texts as names, up to 100 in each other. They
  are copied, so there is a limit for what one value can stand for: 4,194,304 values and 256 MB of text, with everything counted as often as it is there. A list of texts has the same limit.
  A library has up to 65,536 functions and modules, and 1 MB of names, counted the same way. An empty table is a list for the module, which takes it for an empty map where it wants one.
- **An error or a panic is a result too.** An error is a map with a code, a message, and whatever else the module adds. Nothing unwinds from one side to the other.
- **`neoc` may call on any thread, and on several at once,** and never unloads a library. The module has nothing for each VM.
- **A function that can take long is an ordinary one with a flag,** and `neoc` calls it on another thread while the script's other coroutines go on, as the panel decided. It gets copies of its arguments, which count for the memory limit of the script. What it does on threads of its own is no matter of
  the script: that sees a plain function, which it can call wherever it can wait. Async code needs a runtime that the library brings along, because each library has its own copy of a crate such as tokio.
- **Only kinds of values and flags of functions are added.** `neoc` refuses a module with one that it does not know. Any other change gets a new symbol, and `neoc` keeps the old one.
- **Rust authors use the crate `neoc-module`,** which takes ordinary functions as `Vm::offer` does. The interface is plain C, so other languages can follow it.
- **`native.luau` stands for the library.** `require` finds it as any file, and Luau's checker reads its types. `neoc` loads the library next to it instead.
- **Loading a library needs the [permission](2026-12-25-allow-scripts-modules-by-name.md) for its module,** by the name of its folder, which for a package is
  that of its repository in lower case. `neoc` checks it before it opens the file, because opening it already runs its code. A name means one module for all VMs of a run: a
  second one from somewhere else is an error, and so it is for `neoc install`. Questions and refusals say where the module is from.
- **A package cannot have a library among its files,** in any folder: `native.so`, `native.dylib` or `native.dll`, in upper or lower case. `neoc install` says that a package has native code only if its release declares it.

## Consequences

- A new version of `neoc`, Rust or Luau needs no new build of a module.
- A call takes about 150 instructions more than one of `neoc`'s own functions, and loading a library about 80,000, once.
- `neoc` is about 70 KB larger, and a script without a native module starts with 0.1% more instructions.
- Only plain data goes from one to the other yet. Objects with methods, as the old neoc's modules have, come next, as a new kind.
- A function holds up the whole script until it returns, unless it has the flag for another thread. Nothing can stop either kind: a limit, or the end of its VM, only comes once a call without the flag has returned. One with the flag
  goes on by itself after a limit has stopped the script, and nobody gets its result, until `neoc` ends. One that has not started by then is not called any more. If a script
  only closes the coroutine that called it, the script still waits for it before it ends, as with every call.
- A call with the flag costs the copies of its texts, and a way to another thread and back.
- Each call that waits holds a thread, and the process has up to 512 of them for all its VMs, because each VM is quickly made and threads are not only ours. Whoever waits for thousands of things at once needs another flag, with which `call` only starts the work and gets a function to call when it is done. So do callbacks. A
  stream is an object with a method that blocks until the next part is there.
- `neoc` says for plain data only that it is some. What is missing or wrong in it, the module must say.
- An error of `neoc-module` has only a code and a message yet. A module that is written against the interface itself can add more.
- Each VM, such as one from `vm.create`, loads a module again, but the library is there once for the process. So a module cannot keep something for one VM. What it keeps is there for all of them, and it must be ready
  for several threads.
- Two modules that happen to have one name cannot be used together. One of them needs another name for its repository or folder.
- `neoc` checks the names, kinds, flags and sizes that a module gives. It has to trust the pointers, and that a function does what it says. A wrong pointer ends `neoc`, and one that was allowed can do whatever the user can.
- `neoc-module` is not published. Until then, authors need a copy of this repository, as [the guide](http://pages.beluga-sirius.net/neoc2-docs-9678d1/publish-a-package.html) says.
