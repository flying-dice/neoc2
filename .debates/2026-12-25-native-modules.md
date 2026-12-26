# 2026-12-25: a panel on native modules

The same panel as for [packages](2026-12-25-packages.md). The outcome is in [the decision](../decisions/2026-12-25-let-native-modules-only-describe-themselves.md).

## A module only describes itself

- **For (all seven).** Whoever built modules for one version of the program regrets it: Go's [`plugin`](https://pkg.go.dev/plugin) needs the same compiler and sources on both sides, Deno
  [gave up its Rust plugins](https://deno.com/blog/v1.13), and Node.js made [Node-API](https://github.com/nodejs/node-eps/blob/master/005-ABI-Stable-Module-API.md) because add-ons had to be built again for each version. The old neoc's modules share its Lua, which
  cost it Windows. Where the script describes the C functions, [a wrong type is a crash](https://bun.com/docs/runtime/ffi); here the module's own compiler writes the description. Python moves towards [describing](https://peps.python.org/pep-0793/) too.
- **Against.** With an interface that modules can call, they can do nearly everything: call back, build any value, say how much memory they hold. Here each such wish is a new kind or a new symbol, and none of the
  existing modules for Node.js or Python fits. Answer: that surface must be kept forever, and Bun crashes where it lacks a part of Node's.

## Functions that wait

- **For threads first (all seven).** The module blocks, and `neoc` calls it on another thread: Go's [`cgocall`](https://github.com/golang/go/blob/master/src/runtime/cgocall.go), Python's [`to_thread`](https://docs.python.org/3/library/asyncio-task.html), Deno's
  [`nonblocking`](https://deno.com/blog/v1.15), which came later and changed no library, and Lute's [`runInWorkQueue`](https://github.com/luau-lang/lute/blob/b1d3dcad298748ccfaa45a6db4728b0e7c8c5585/lute/runtime/src/runtime.cpp#L395). Streams are objects with a method `next` that blocks. Of the old neoc's 16 modules 9 wait, one has streams, and two call back.
- **Against.** Each call that waits holds a thread and cannot be cancelled. libuv's pool has [4 threads](https://docs.libuv.org/en/v1.x/threadpool.html), and a few long waits stop everything else. Thousands of connections need polling or completion. Answer: those
  need a symbol of their own, after neoc's event loop has shown what it needs. Node-API added them in its version 4.
- **Outcome, all seven: threads first**, and `flags` in each function, zero today. `neoc` refuses bits that it does not know. With it, a function can say later that it blocks.

## Tables and optional values

The old neoc's three sample modules hand over options and rows as tables, optional values, and errors with fields. None could keep its functions with numbers, texts, lists of texts and objects.

- **Later.** Kinds can be added at any time without breaking a module, and objects with methods can stand in until then.
- **Records with declared fields.** `neoc` would check them as it checks arguments. But each shape needs a description of its own, and a row of a database has none until it is read.
- **One kind for any plain value**, nested lists and maps, in both directions. That is how options and rows look in scripts. What it loses is the check by `neoc`: the module must look at what it gets.
- **Outcome, all seven: the kind for any plain value, now.** A module can check records on top of it, in `neoc-module`, without a change of the interface. `nil` in it is the optional value. The rule for an empty table must be written down, and
  an error can have more fields than its code and message.
