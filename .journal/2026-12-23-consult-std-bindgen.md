# 2026-12-23: consultants on std and the bindgen

**Asked:** how to decide what to offer, objects, containers of any type, NaN, 64-bit integers, generated source and types. We intended what today's
decisions propose, before the changes below.

**Take**
- One fixed type for a 64-bit integer. Deno and NumPy left types that depend on the value; Node.js and Bun still pay for rounding. All asked for an
  explicit, exact way to a number.
- Say which call ended a loop (Go, Python). Bun's SQLite ends loops as we intend; Python's `dict` too, though not when a value is replaced.
- Commit what is generated, pin the compiler, let CI compare (all six). One file for all platforms needs marks for each (Go, Deno).
- `setup` as in Lute, but into the project, so that every checker finds the types. Compare signatures, not only names (Python, Deno, Bun, Lute).
- Reading a refused name is already the error. We intended a function that fails when called, but then `if std.x then` lies (Node.js, Deno).
- 64-bit integers in the order of keys: we had left them out (Python).

**Leave**
- A list of names to refuse, such as `exit` (Go, Bun). A command line wants `exit`. A server will need a way to say no.
- An error for a file closed by the collector (Node.js). No rule can tell what must be closed. `std.mem.drop` closes it at once.
- The strongest objection: Luau's authors [took their own integer out](https://github.com/luau-lang/rfcs/pull/269), as it never felt natural (Lute).

**We were wrong:** Luau's collector can see what Rust holds since 0.731 (Lute). It is behind a flag, so tables in containers are "not yet", not "never".
