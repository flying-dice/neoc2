# Pass objects among several results of a native function

Date: 2026-12-30

## Status

Proposed.

## Context

Bindings in a program can give an object as one of several results, such as the two ends of `std::io::pipe` or a `Layout` with a number. A native module could not: its report listed 11 such signatures of `std`. [The ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/64) asks for them, and for them to behave as in bindings.

The [kind of 2 or 3 results](2026-12-29-say-every-kind-of-several-results.md) has room for their kinds, but not for the type of each object. [The kinds of 4 or more](2026-12-30-list-the-kinds-of-more-results.md) stand in a list behind the parameters, whose elements have a place for the type.

## Decision

- **Several results with an object are listed, also 2 or 3 of them.** The type of each object is in the list, and the function's own result has no type. Two or three values without an object keep their kind, bit for bit, and `neoc` refuses them listed. No flag, kind, symbol or struct changes.
- **With a result that the function declares, each object in it is `neoc`'s,** also if `neoc` raises an error for one of the values. `free` of the result frees only the array and the other payloads. With an error or a panic, the library has freed what it made.
- **`neoc` takes all objects before it gives the first value,** so that an error for a later value leaves each of them with an owner.
- **A package names this as `objects_in_results`,** and no older name changes its meaning.
- **A generated module keeps the signatures that it had.** A function with several signatures gives up those with an object among several results first.

Not chosen:

- **A second free function for the result, which also frees the objects.** `neoc` would have to know which objects it has already taken, and the types already say how to free each one.
- **A table with the values.** A script would get other results than with bindings.

## Consequences

- An older `neoc` refuses a library with such a result when it loads it, with "needs a newer version of neoc": it wants more than 3 listed values, and none of them an object.
- The first interface has no types of objects, so `neoc` refuses such a function there, as for other objects.
- A function on another thread, one that can ask whether anybody waits, and one in an `Either` still cannot have them.
- An [entry of a loop](2026-12-29-loop-over-objects-of-native-modules.md) still cannot: it is never listed.
