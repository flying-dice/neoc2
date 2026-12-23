# 2026-12-23: consultants on calling Rust, and on failures

**Asked:** how should a script call native code, and what happens when that code fails? We intended functions that read their arguments one by
one, errors raised from inside them, and a panic that ends the process.

**Take**
- Typed functions, with glue made from the Rust signature, as the main way in. All six say so. Deno (`#[op2]`), Python (PyO3) and Node.js and Bun
  (napi-rs) do it. `State` stays as the low-level layer.
- `Result` in the signature; its `Err` becomes the script's error after the function has returned. Never raise from inside a bound crate.
- An error code beside the message, so that scripts need not match text (Node.js, Deno).
- `require` instead of globals, and Luau types generated from the same signature. Lute writes its types by hand and
  [they drift](https://github.com/luau-lang/lute/pull/459).
- A small, versioned C interface for prebuilt modules. Go's `plugin` and Deno's Rust plugins failed without one.

**Leave**
- Native signatures declared in the script (`bun:ffi`): nothing checks them.
- A special kind of error for panics that ordinary handlers miss ([PyO3](https://github.com/PyO3/pyo3/issues/3918)).

**Open, for the owner:** a panic. Go's templates, PyO3 and Luau itself (for C++ exceptions) turn it into an error; napi-rs can; Deno's program exits.
With whole crates bound, one bad index in any of them would end the program.

**To test:** a crate that guards a callback into a script with `catch_unwind` may end the process on an ordinary script error.
