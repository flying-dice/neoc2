# 2026-12-29: consultants on objects of native modules

**Asked:** a second symbol `neoc_module_v2` with a table of object types, `neoc` as the owner of each handle, and types for editors that are generated.
What we propose is in [the decision](../decisions/2026-12-29-let-native-modules-hand-over-objects.md).

**Take**
- A close that the script calls, with the collector only as a backup. All six asked for it: a database that waits for the collector stays open.
- One state for each handle, under an identity of our own, marked as gone before the library frees the object. Deno freed objects twice from
  [the collector and the end](https://github.com/denoland/deno/pull/36556), and [crashed](https://github.com/denoland/deno/pull/36551) when it went by the library's pointer.
- A rule for the thread that frees an object, and a running call that keeps its object. PyO3 had to
  [forbid](https://github.com/PyO3/pyo3/pull/3176) freeing on other threads later.
- A type is an entry of one library, checked by `neoc` at each call. Tags that addons check if they like came late to
  [Node.js](https://github.com/nodejs/node/pull/28237).
- A way for the library to say how much memory an object holds, as Node.js has with
  [`napi_adjust_external_memory`](https://nodejs.org/api/n-api.html#napi_adjust_external_memory).
- A test that compares the types with the library, as Python's [`stubtest`](https://mypy.readthedocs.io/en/stable/stubtest.html) does. Lute's are written by hand, and drift.

**Leave**
- "Exactly once" without exceptions: the process can end during a call. The decision names who frees an object in each case.
- Freeing later from a queue. Node.js's memory [grew without end](https://github.com/nodejs/node-addon-api/issues/1140) in loops that never wait.
- A size at the start of each struct (Bun), and optional entries (Python). Flags that an older `neoc` refuses are what v1 has already.
