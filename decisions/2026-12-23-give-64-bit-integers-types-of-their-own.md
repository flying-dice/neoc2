# Give 64-bit integers types of their own

Date: 2026-12-23

## Status

Proposed

## Context

A Luau number is exact up to 2^53. `u64` and `i64` go further, and the features ask for every digit. Luau had a 64-bit integer behind a flag, and
[took it out again](https://github.com/luau-lang/luau/releases/tag/0.747).

| What a Rust `u64` could become | Good | Bad |
|---|---|---|
| a value of its own type | exact, and always the same type | `count > 5` is an error, and `count == 5` is false |
| a number when it fits, else a type of its own | small values just work | a script that was tested breaks on the first large value |
| a number, or an error when it does not fit | simplest | large values cannot be used at all |

Deno did the second and [changed to the first](https://github.com/denoland/deno/pull/23981). NumPy also gave up [types that depend on the
value](https://numpy.org/neps/nep-0050-scalar-promotion.html). Node.js and Bun round by default, and [different files got the same
number](https://github.com/nodejs/node/issues/12115).

## Decision

The first. `u64` and `i64` are types of their own, whatever the value.

- They print every digit, and compare with their own type. They calculate with their own type and with whole numbers, and the result has their type.
  `u64` with `i64` is an error, and so are going out of range and dividing by zero.
- `count:tonumber()` gives a number, or an error if that would lose a digit.
- A parameter takes a number too, if it is whole and in range.
- `usize` and `isize`, which are lengths and positions, are numbers, and an error beyond 2^53.
- 128-bit integers are refused for now. That includes `Duration::as_millis`; `as_secs_f64` works.

They are Luau's tagged light userdata: no memory is allocated.

## Consequences

- `count == 5` is false in silence, and Luau offers no way to change that. Its checker reports it, [in strict
  mode](2026-12-23-ship-luau-types-as-a-file-that-require-finds.md).
- `count > 5` stops the script with an error. Both need `count:tonumber()`.
- As keys of a Luau table, `5` and `u64` 5 differ.
- A call that takes and returns one took 16% longer than with a number. Kept in memory of its own, it took 89% longer than with a number.
- A few methods in std return a `u64` where numbers would do, such as the size of a file. Scripts write `:tonumber()` there.
