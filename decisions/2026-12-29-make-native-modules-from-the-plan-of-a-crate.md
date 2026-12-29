# Make native modules from the plan of a crate

Date: 2026-12-29

## Status

Proposed.

## Context

The bindgen makes bindings that are built into a program. [Native modules](2026-12-25-let-native-modules-only-describe-themselves.md) are built apart and
installed as packages, but their authors write each function and its Luau types by hand. Nothing keeps the two together.

The interface of native modules carries less than bindings in the program: no loops, no pairs and nothing async. v1 has no objects either, and
[v2 adds them](2026-12-29-let-native-modules-hand-over-objects.md). So not all of a crate fits.

[The consultants](../.journal/2026-12-29-consult-native-modules-from-a-crate.md) told how others deal with both.

## Decision

- **One plan.** The bindgen derives what a native module offers from the plan that the bindings, the types and the report come from. It prints the
  source of the library, `native.luau` and a report.
- **rustc decides what fits,** [as for the bindings](2026-12-24-ask-rustc-what-a-crate-offers.md): it knows whether the traits of `neoc-module` hold for a
  type, and builds the source.
- **What does not fit is left out, and the report says why.** The command succeeds and says how many functions that are. No type becomes `any` instead.
- **A text that a function borrows is copied,** and the library frees the copy once `neoc` has read it.
- **A value of a type of the crate is an object,** if the type has a public name and each type parameter has a default: what is in a value of another one
  has a type of `luau-vm`.
  Rust does not let the library implement `ScriptObject` for a type of another crate, so the source has one wrapper, `Held<T>`, and implements it for
  `Held` of each type that an offered function takes or returns, for the systems on which one does. The methods are the functions in the table of
  the type that take such a value first.
- **`native.luau` says what the library has:** the index of a type has its methods only, and the type is another one than in bindings.
- **What the interfaces cannot carry waits** for one that can.

## Consequences

- A developer can make a package from a crate without writing the connection, also from one that belongs to somebody else.
- The same crate can offer less as a native module than in the program. To read a missing name gives `nil`, and not the reason, because the
  interfaces have no place for one. Luau's checker finds it before.
- A `neoc` that does not know objects refuses the whole module once one function has an object, also for its other functions. So an update of the
  bindgen, or of a crate, can make a package need a newer `neoc`.
- Two packages that are made from the same crate do not take each other's objects, and Luau's checker cannot tell: their types say the same.
- The code of an error is worked out in two places, `luau-vm` and `neoc-module`. A test compares them.
- The package needs `luau-vm` where the bindgen runs, because the plan starts with it. The library does not contain it.
- An update of a crate can lose a function without an error. It shows in the difference of the committed files.
