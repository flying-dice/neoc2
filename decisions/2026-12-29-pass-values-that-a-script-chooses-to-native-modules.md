# Pass values that a script chooses to native modules

Date: 2026-12-29

## Status

Proposed.

## Context

[Containers are compiled for one type of value](2026-12-23-compile-containers-for-one-type-of-value.md): `Item` of `luau-vm`, which is whatever boolean, number, text or 64-bit integer a script puts
in. A native module does not have `luau-vm`, so it can offer no `BTreeMap<K, V>`. In std, 259 signatures are missing for that.

The interface has plain data, but no 64-bit integers in it, and [an older `neoc` or module would not notice one](2026-12-29-carry-more-signatures-as-plain-data.md) before a call.

| Way | Why not |
|---|---|
| 64-bit integers as numbers | They lose digits, and `5` and `u64` 5 would no longer be told apart when they come back. |
| New kinds inside of `DATA` | Nothing refuses the library when it loads. |
| `neoc` keeps the values, and the library has a number for each | A map could not order or compare them without a call into `neoc`. |

## Decision

- **Three declared kinds:** `ITEM` for an argument or result, `OPTIONAL_ITEM` for a result that can be `nil`, and `KEY` for an argument that the library compares. The payload is a `Data` that is a
  boolean, a number, a text, a `u64` or an `i64`. Only behind these kinds can a `Data` be an integer.
- **An item can be one of [several results](2026-12-29-say-every-kind-of-several-results.md),** such as a key and its value.
- **An entry of a loop can be several results too.** As Luau only ends a loop where the first value is `nil`, that one cannot be `nil`, and not all of them together. The later ones can be. An entry has
  3 values at most, as [the kinds of more](2026-12-30-list-the-kinds-of-more-results.md) are not in the number that says what a loop gives.
  `kind::can_be_entry` says this for `neoc` and for `neoc-module`. An older `neoc` refuses a library with such a loop, since its result was to be one value.
- **`neoc` checks a value before the call,** also that a `KEY` is not NaN. So the library refuses nothing, and a function that takes an object can have such an argument too.
- **`neoc-module` has `Item` and `Key`** with the order, equality and hash of those in `luau-vm`. Both use the same code for these, so a map in a library behaves as one that is built in.
- **Generated modules name `Item` and `Key` of `neoc-module`** where bindings name those of `luau-vm`, so they have containers. A function that takes a value that can be anything, as
  `std::mem::drop` does, is not in them until [native modules take any value](2026-12-30-let-native-modules-take-any-value.md), and neither is one that takes an `Option` of an item.
- **A library asks for memory before a container grows,** as [the bindings do](../requirements/MODULE-BINDGEN.md): Rust would end the program without it. The functions for that are now
  in `neoc-module`, and `luau-vm` has them from there. A library also asks before it copies the text of an item.
- **Tables, functions and objects are no items.** They have an identity. A function that only takes a value [needs none of it](2026-12-30-let-native-modules-take-any-value.md).

## Consequences

- An older `neoc` refuses a library that uses one of these kinds, or a loop with several results, when it loads it. A package [names them](2026-12-30-let-packages-name-what-their-library-needs.md)
  as `items` and `several_in_loops`, so that a user learns it before the installation.
- The library copies each text that it keeps, and `neoc` does not count that for the limit of the script, as for all memory of a library.
