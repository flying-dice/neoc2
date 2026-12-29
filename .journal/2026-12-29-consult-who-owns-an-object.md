# 2026-12-29: consultants on who owns an object of a native module

**Asked:** what keeps an object alive while a function uses it: a share for each call on another thread, the same for one call at a time, or no other threads at first.
We use [the last one](../decisions/2026-12-29-let-native-modules-hand-over-objects.md), as all six advised.

**Take**
- Objects on one thread, as in Node.js's and Bun's SQLite, and in [Deno's](https://github.com/denoland/deno/blob/main/ext/node_sqlite/database.rs).
- Refusing it when the library is loaded. PyO3 checks the thread at run time, and an object that is dropped on the wrong one is
  [never freed](https://github.com/PyO3/pyo3/pull/3176).
- "Not safe for other threads" as the default for ever. PyO3 asked for `Sync` [later](https://github.com/PyO3/pyo3/pull/4566), and that broke classes.

**Leave:** freeing with the last share on any thread. Lute [corrupted its registry](https://github.com/luau-lang/lute/pull/1447) that way.

**When methods may run on other threads**, each call needs a share and a mark, to read or to change, among its arguments until the result is copied, also after its request was stopped. In Lute, a read that
was canceled [can lose its file](https://github.com/luau-lang/lute/blob/b1d3dcad298748ccfaa45a6db4728b0e7c8c5585/lute/fs/src/fs_impl.cpp#L47-L64) while it runs, by our consultant's reading. Go and Bun would start with one call at a time.
Memory that grows on another thread must also reach the VM's threshold for collecting.

**What it costs:** one slow query holds up all requests of a VM, and all six expect us to regret that first.
