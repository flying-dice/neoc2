# List the kinds of more results of a native function

Date: 2026-12-30

## Status

Proposed. [Passing objects among several results](2026-12-30-pass-objects-among-several-results.md) lists the kinds of 2 or 3 values too, if one is an object.

## Context

A script gets the values of pairs in each other one after the other, as for `((String, f64), (bool, Vec<String>))`, up to 8. Native modules refused each pair in a pair, among them five functions of Lute's library. [The kind of several results](2026-12-29-say-every-kind-of-several-results.md) has room for three kinds.

## Decision

- **Two or three values keep their kind, bit for bit.** A `neoc` that knows those kinds still loads a library that has no longer result.
- **For 4 to 8 values, the kind says only how many there are,** with a bit of its own, and whether all can be missing together.
- **Their kinds stand behind the last parameter of the function,** in the same array, which still counts only the parameters. So no struct, symbol or other kind changes, and `neoc` checks each of these kinds when it loads the library. An older `neoc` does not know the bit, and refuses the library with "needs a newer version of neoc".
- **A generated module gives one flat tuple for pairs in each other.** A pair that ends with an `Option` of a pair inside another pair stays out: its `None` is one `nil` in place of two results, which no kind says.

Not chosen:

- **Plain data.** A script gets one table for it instead of several results, and it has no 64-bit integers.
- **5 bits for each kind.** 8 of them do not fit into a number of 32 bits.

## Consequences

- A library with such a result needs a newer `neoc` for all its functions, also for those without.
- A package [names this need](2026-12-30-let-packages-name-what-their-library-needs.md) as `listed_results`.
- Two signatures of one name cannot both be in a module if one has several results and their kinds differ. `Either` also compares the kinds behind the parameters, as two lists of them can have the same number.
- An object among several results and several values for each entry of a loop stay out.
