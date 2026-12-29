# 2026-12-29: how others make native modules from a description

**Asked:** the six consultants: the bindgen writes the source of a native module and its Luau types from one plan. What v1 cannot carry is left out and
listed. How do others keep the two together, and what do they do about signatures that do not fit?

**Take**
- Go: leave out what does not fit. gomobile failed at first, and [changed to skipping](https://github.com/golang/mobile/commit/390f7b38134a84843394159dc1d11a0e51c82f75).
  Its users then asked to [see what is missing](https://github.com/golang/go/issues/41937). So the command says how many functions are left out, and a report names each with the reason.
- All six: one plan does not prove that the built library has what the types say. Bun, Python and Lute have had such differences. So a test loads the
  library and compares its own table with `native.luau`, and runs the same calls against the embedded bindings.
- Five of six: an update must not lose a function unnoticed. The three files are committed, so a difference shows it, as with those of std.
- Go: an error of rustc that no function causes is an error of the command, and no reason to leave out functions.
- Node.js, Python: a type that the module cannot carry is never `any`. napi-rs [falls back to it](https://github.com/napi-rs/napi-rs/blob/main/crates/backend/src/typegen.rs), and mistakes then pass.

**Leave**
- Node.js, Deno: marks on each function, where one that does not fit stops the build. The crate can belong to somebody else.
- Go, Python, Bun: an option that fails when something is missing. The committed report does the same without a list to maintain. It can be added later.
- Node.js, Bun, Python: pass on a text that points into an argument. The interface allows it, but the copy is right for every function, also where the
  text comes from elsewhere. It costs one allocation for each such call.
