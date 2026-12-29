# 2026-12-29: ask a real language server

`luau-lsp` 1.71.0, over its protocol, with `@rust/std`, the native module of `orchard` and the types of `lute setup`.

- An alias in `.luaurc` is all it needs, also one that starts with `~`. It answers in well under a second, with the 2 MB of types for std.
- It can report one mistake twice, for ranges that overlap. So the scenarios compare lines, not counts.
- A value of `@rust/std` has all functions of its type, so `duration:` offers `from_secs` too. An object of a native module has its methods only.
- Two equal `Duration`s of `@rust/std` are not `==` in a script, and the checker takes the comparison. `==` compares objects, not what is in them.
- `std.cmp.max(10, 9)` gives `9`, since only the signature for texts is there and Luau passes a number as a text. The checker reports it.
