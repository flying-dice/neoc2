# 2026-12-29: how others keep a stopped script from starting callbacks

**Asked:** the six consultants: Luau's C code starts error handlers, metamethods and `coroutine.finally` functions without asking whether the script was
stopped. We ask where such a function is entered (A). The other way is to ask at every dispatch too, each optimised built-in included (B).

**All six chose A.** None knows a runtime that compiles to native code and asks at each built-in. goja, written in Go, asks at each instruction, but only
interprets. Python [moved from most dispatches to calls and loops](https://github.com/python/cpython/commit/4958f5d69dd2bf86866c43491caf72f774ddec97) in 2021.

**Take**
- Node.js, Bun, Deno and Python: the stop must last. V8, JavaScriptCore and Python clear it once it is raised, and
  [native code could start scripts again](https://github.com/denoland/deno/pull/37431). Ours stays until the script has ended, and for good if the host stops it.
- goja, V8 and [the RFC of `coroutine.finally`](https://github.com/luau-lang/rfcs/blob/master/docs/function-coroutine-finally.md): cleanup that waits may be dropped. Ours is refused at entry.
- Node.js and Bun: the host's own cleanup goes on, but cannot start the script. Ours is known by its state, which runs no script.

**Leave**
- Deno: a check when a coroutine goes on. After a stop by the host, the loop gives no more turns. With a time limit, one that had yielded still goes on to its next loop
  turn, call or return.

**Python and Go warned** that a stopped script leaves half-made changes. So whatever outlives it must belong to the host. When Luau is updated, look for new places where
C code starts a function: the build only notices if one of the four has changed.
