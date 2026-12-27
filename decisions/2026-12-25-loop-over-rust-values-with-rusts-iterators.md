# Loop over Rust values with Rust's iterators

Date: 2026-12-25

## Status

Decided by the panel of consultants, 6 to 0 in each point, at the owner's request that a panel settles such questions. The owner has not confirmed
the outcome.

## Context

Scripts hold values of Rust, such as a `BTreeMap`. Two accepted decisions say [what is in one](2026-12-23-compile-containers-for-one-type-of-value.md)
and [what ends a borrow](2026-12-23-let-use-of-an-object-end-its-loans.md). Open was how a script loops over one, which of Luau's operators it gets,
what it can do with Rust's iterators, and what Luau's checker knows. [The debate](../.debates/2026-12-25-loops-over-rust-containers.md) has both sides
of each.

## Decision

- **`for key, value in map` runs Rust's own iterator**, through Luau's `__iter`, for every type whose reference is `IntoIterator` in Rust. Each step
  gives copies of the key and the value. If the map changes, the next step is an error that names the call.
- **A value has only the methods of Rust.** There is no `#map`, `map[key]` or `map[key] = value`, unlike in the first neoc, whose map objects have
  them. Rust's traits do not say what these would mean, and keys would hide methods. `#map` alone would clash with nothing, and can come if scripts
  want it.
- **An iterator of Rust works in `for`, and has `next`.** It has no adaptors that take a function of the script.
- **The Luau types are generic.** The methods are part of `BTreeMap<K, V>`. In the table of the module, only the functions that make one have full
  types. The methods are listed there too, with `any` for `self`, and Luau's checker does not check that argument.

## Consequences

- To change what is under the current key ends the loop too, though Lua and Python allow that. The error should say what to do instead: collect the
  keys first. It can name `retain` once scripts can pass functions.
- A loop costs a call into Rust for each entry, and no copy of the whole map.
- The generic types need Luau's new solver, which its tools take by default. The old one does not put `string` for `K` inside the type of a value with
  a metatable, and reports mistakes in correct scripts. Types that both solvers take would lose the type of the key and value in a loop. This came up
  when the types were made, after the debate, and no consultant was asked about it.
- Luau ends a loop at the first `nil`. So a type whose iterator gives an `Option` cannot be looped over.
- If real scripts keep writing the same chains, adaptors come as a Luau module over any iterator.
