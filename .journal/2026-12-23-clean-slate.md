# 2026-12-23: clean slate

The old neoc went through many versions, and nobody could say what each part cost. neoc2 starts again. No old code is copied, and old findings are
ideas to test again.

**Chosen, open to challenge**
- Luau 0.751 from its authors, unmodified. It has no 64-bit integers; the old neoc's 0.740 had them. `i64` and `u64` need an answer before typed functions.
- A panic in a Rust function ends the process: the cheapest safe choice. A server may want an error instead.
- How we judge our own changes: a call to Rust and starting a VM take no more instructions than the same in C++, and no change adds more than 0.5%. Instructions, because they repeat on a busy machine. Timings confirm.
- The 10 ms and 50 ms in the features are first targets, not measurements.
- The spec is `requirements/features/*.feature`. Each product has one page beside them, with its now, next and later.

**From the old neoc, to test again**
- A Luau error is a C++ exception. If it reaches `catch_unwind`, the process ends.
- Luau raises an error on text over 1 GB and on tables over 2^26 places.
- Registering functions costs every VM; making them on first use may be cheaper.
- Compiling a script costs far more than loading its bytecode again.
- Pausing a script can perhaps crash native code. Settle this before native code goes in.

Where it came from: `flying-dice/nc/neoc-api-corpus`, `HANDOVER.md` and `research/`.
