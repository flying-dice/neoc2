# 2026-12-24: where method calls lose to Node.js

`compute/method-calls` is where neoc is furthest behind Node.js. These are processor cycles for one call on an Apple M5, over 30 million calls or more:

| | Cycles |
|---|---|
| neoc, Luau's interpreter | 53 to 55 |
| the same with native code | 38 |
| the same with Luau's inliner, no native code | 48 |
| Node.js | about 4 |
| Node.js without inlining | 8 |
| Node.js without its compilers (`--jitless`) | 76 |

- **The interpreter is not slow.** Of its 55 cycles, 21 change the field, 17 enter and leave the function, 12 find the method, and 4 are the loop.
- **Node.js wins by removing work,** which Luau's native code does not do. With the body written into the loop by hand, native code still takes 21.
- **Luau's inliner loses most of its gain again:** it finds the method with `GETTABLEKS`, which has no short way through `__index`. With one added,
  48 became 41. With native code, the inliner makes no difference.
- **Compiling only busy functions waits for the garbage collector.** A loop that allocates nothing is never compiled.
- **Native code can be stopped:** Luau's `interrupt` callback ended endless loops in it as fast as in the interpreter.
