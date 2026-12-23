# Calculate with 64-bit integers exactly or not at all

Date: 2026-12-23

## Status

Proposed

## Context

[64-bit integers have types of their own](2026-12-23-give-64-bit-integers-types-of-their-own.md) and calculate with their own type and with whole
numbers. That leaves open what some operators and values do. A Luau number divides `7 / 2` into 3.5, which no integer can be. In
[JavaScript's `BigInt`](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/BigInt) and in
[LuaJIT](https://luajit.org/ext_ffi_semantics.html), which have no `//` for this, `/` drops the fraction.

## Decision

A result is exact, or it is an error. Where the answer can wait, it is an error too, because allowing it later breaks no script.

| In a script | What happens |
|---|---|
| `a / b` | the result if it is whole, otherwise an error that names `//` |
| `a // b` | rounds down, as with numbers |
| `a % b` | has the sign of `b`, as with numbers |
| `-a` | works, unless the result is out of range |
| `a ^ b` | an error, Luau's own |
| the other operand is a fraction, NaN, infinite, or 2^127 or more in size | an error |
| the other operand is a negative number, as in `count + -1` for a `u64` | works, if the result is in range |
| the other operand, or the argument for a `u64` or `i64`, is a text such as `"5"` | an error: Luau would round it first |
| `a .. "text"` | joins them, as with a number |
| `typeof(a)`, `type(a)` | `u64` or `i64`, and `userdata` |
| a parameter of one type gets the other | an error, also when it is in range |

The types are made when a VM is first offered a function that returns one.

## Consequences

- `total / 2` can work in a test and fail on an odd total. The error says what to write instead.
- A literal above 2^53 can be rounded by Luau before neoc sees it: `9007199254740993` becomes `9007199254740992`, which is accepted without an error. To
  get such a value safely, take it from a Rust function, for example one that reads it from a text, or calculate it from a `u64` or `i64`.
- `u64` 5 `==` `i64` 5 is false in silence, as with a number, while `<` between them is an error.
- `usize` and `isize` parameters take a text, as other numbers do.
- An object with its own `__add` must be on the left: `price + count` works, `count + price` is an error. `..` is alike.
- `string.format("%s", count)` and `table.concat({ count })` are errors, as Luau takes only texts and numbers there. `tostring(count)` and `{count}` in a
  text work.
- `tonumber(count)`, Luau's own, gives `nil`. Only `count:tonumber()` works.
- A VM that is offered no such function pays nothing. The others pay once, about 5% of what starting a VM takes.
