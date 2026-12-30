# Say every kind of several results of a native function

Date: 2026-12-29

## Status

Proposed. [Listing the kinds of more results](2026-12-30-list-the-kinds-of-more-results.md) extends it to 8 values and to pairs in each other, and
[passing objects among several results](2026-12-30-pass-objects-among-several-results.md) to objects.

## Context

Native modules cannot have [functions that return several values or an optional 64-bit integer](2026-12-29-carry-more-signatures-as-plain-data.md), about 200 of Rust's std. Plain data has no 64-bit integers, and a function has one result.
[Only kinds and flags are added](2026-12-25-let-native-modules-only-describe-themselves.md) to the interface, and `neoc` refuses a library with one that it does not know.

[The consultants](../.journal/2026-12-29-consult-kinds-for-several-results.md) told how others deal with this.

## Decision

- **An optional 64-bit integer has a kind of its own,** one for `u64` and one for `i64`, as an argument, a result, or one of several results. Its payload is the integer and a word that says whether it is there, 0 or 1.
- **Several results are one kind that says them all.** A kind is a number of 32 bits, and those of single values fit into 8. So the lowest byte is the kind of the first value, the next one that of the second, and the third that of the
  third. The highest byte says whether all can be missing together, which is one `nil` in the script.
- **`neoc` checks each of these kinds when it loads the library.** An older `neoc` knows none of these numbers, and refuses the library with "needs a newer version of neoc".
- **Objects are not among several results yet,** and an [entry of a loop](2026-12-29-loop-over-objects-of-native-modules.md) is still one value that cannot be `nil`. So `neoc` refuses a loop that gives several results or an optional
  integer.
- **Generated modules do not convert between numbers and texts where Rust's caller could have passed either.** `std::cmp::max` takes only texts from scripts, but in Rust also numbers. So `max(10, 9)` is an error, and not `"9"`. A function that
  takes only a text in Rust still takes a number from a script, as Luau's own functions do.

## Consequences

- Both interfaces, v1 and v2, have these kinds, and no struct, symbol or older kind changes. Libraries that were built before work as they did.
- A library with one of these kinds needs a newer `neoc` for all its functions, also for those without.
- A function written by hand can have up to three results. A generated one has two, as the bindings do. One with an object or another pair among them stays out, and the report says why.
- Two signatures of one name cannot have different results if one has a new kind. The generated module then keeps those that it had before, and the report lists the others.
- A function that takes an object for itself beside an argument that could be either stays out, as a wrong value would destroy the object.
- Only the arguments that could be either go through plain data, and texts in them are copied. The others keep their kinds, so a 64-bit integer can stand beside them. `max` in the bindings of a program still converts.
