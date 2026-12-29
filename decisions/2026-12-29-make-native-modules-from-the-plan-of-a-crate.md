# Make native modules from the plan of a crate

Date: 2026-12-29

## Status

Proposed.

## Context

The bindgen makes bindings that are built into a program. [Native modules](2026-12-25-let-native-modules-only-describe-themselves.md) are built apart and
installed as packages, but their authors write each function and its Luau types by hand. Nothing keeps the two together.

The interface of native modules, v1, carries less than bindings in the program: no objects, no loops, no pairs, one signature for each function and
nothing async. So not all of a crate fits.

[The consultants](../.journal/2026-12-29-consult-native-modules-from-a-crate.md) told how others deal with both.

## Decision

- **One plan.** The bindgen derives what a native module offers from the plan that the bindings, the types and the report come from. It prints the
  source of the library, `native.luau` and a report.
- **rustc decides what fits,** [as for the bindings](2026-12-24-ask-rustc-what-a-crate-offers.md): it knows whether the traits of `neoc-module` hold for a
  type, and builds the source.
- **What does not fit is left out, and the report says why.** The command succeeds and says how many functions that are. No type becomes `any` instead.
- **A text that a function borrows is copied,** and the library frees the copy once `neoc` has read it.
- **v1 stays as it is.** What it cannot carry waits for an interface that can.

## Consequences

- A developer can make a package from a crate without writing the connection, also from one that belongs to somebody else.
- The same crate can offer less as a native module than in the program. To read a missing name gives `nil`, and not the reason, because v1 has no
  place for one. Luau's checker finds it before.
- The code of an error is worked out in two places, `luau-vm` and `neoc-module`. A test compares them.
- The package needs `luau-vm` where the bindgen runs, because the plan starts with it. The library does not contain it.
- An update of a crate can lose a function without an error. It shows in the difference of the committed files.
