# Carry more signatures of native modules as plain data

Date: 2026-12-29

## Status

Proposed.

## Context

[A native module made from a crate](2026-12-29-make-native-modules-from-the-plan-of-a-crate.md) has less than the bindings in a program. Many of the missing functions have only plain values:
several signatures, an `Option` of a whole number, a list as an argument, or two results. A crate can also offer other functions on each system, but the generated files were only for one.

The interface of native modules, v1, has a kind for plain data, which can be `nil`, a boolean, a number, a text or a table. It has one result, and no 64-bit integers in plain data.

[The consultants](../.journal/2026-12-29-consult-coverage-of-native-modules.md) told how others deal with this.

## Decision

- **What fits into plain data goes through it,** and v1 stays as it is: functions with several signatures, optional arguments, lists of texts as arguments, and an `Option` of a whole number that a number of a script holds
  exactly.
- **The library checks such an argument itself.** It chooses a signature by the kinds of the values, as the bindings do, and then stays with it. A wrong argument is a text as an error, at the line of the script.
- **What could go another way than in the bindings does not compile:** two signatures with different numbers of arguments, or `()` as the result of only one of them. Nor does a function that takes an object and has an
  argument that the library can refuse, or two signatures with objects. The bindgen leaves these two out, and the report says why.
- **Nothing is squeezed into another shape.** Two results do not become a table, and a 64-bit integer is not rounded. Such functions stay out, and the report says why.
- **One package is for all its systems.** The plans of the systems become one source, with a `#[cfg(..)]` where they differ, and one `native.luau`, as for the bindings of std.
- **A function that only some systems have keeps its name on the others,** and so does a method of an object. A call there is an error that says where the function is.
- **Generated reports list each signature that the bindings have and a native module does not,** with the reason and the systems. A test makes those of std and Lute again.

## Consequences

- Modules made this way load in every `neoc` that knows v1, unless they have objects.
- The error for a wrong argument has other words where the library checks it: `describe: invalid argument #1 (..)`, and not `invalid argument #1 to 'describe' (..)`.
- Where an argument comes as plain data, which is every argument of a function if its signatures differ in one or have one as plain data, the text `"1"` is no number and the number `1` no text. The bindings convert them, as Luau does. A list with gaps, or one that also has names, is an error too, where the bindings
  read the items. Luau's checker refuses the first, and we would have to copy Luau's own conversion for it.
- An argument as plain data is copied, has the limits of plain data, and cannot have a `u64` or `i64` of a script in it.
- Two results and optional 64-bit integers need new kinds. An older `neoc` refuses a whole library that has one.
