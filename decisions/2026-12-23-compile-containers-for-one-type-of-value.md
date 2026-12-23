# Compile containers for one type of value

Date: 2026-12-23

## Status

Proposed

## Context

`BTreeMap<K, V>` is for any types that the caller chooses. A module is compiled before anybody has written a script, so the choice has to be made for
all of them. One version for each combination made modules of the old neoc large and slow to build. PyO3
[asks authors to write one class for each type](https://pyo3.rs/main/class.html).

## Decision

One Rust type stands for every type parameter that the caller could choose. It holds what a script puts in: a boolean, a number, a text or a 64-bit
integer. Whether it meets the bounds of a function is for rustc to say.

These values have one order: booleans, numbers, texts by their bytes. Numbers and 64-bit integers are ordered together by their exact value, and equal
ones are one key: `5` is `5`, whatever its type. `-0` is `0`. **NaN is refused** where Rust asks for an order or a hash of what is passed in, as Luau
refuses it as the key of a table. Where one is already inside, such as when a list is sorted, it comes after all other numbers.

A table, a function or an object in a container is refused for now, and the error says so. A function that only takes a value in, so that its type
parameter is neither in the result nor in the type it belongs to, does accept any object. `std.mem.drop` is one.

## Consequences

- One compiled version serves all containers. With a type that meets the usual bounds, rustc accepted 27 of the 31 stable methods of `BTreeMap`.
- No map of tables or of objects yet. A script keeps those in a Luau table, and a key or a position in the map.
- To hold tables and functions, Luau's collector must see what Rust holds, or cycles are never freed. Luau 0.751 has a way (`lua_setuserdatamark`),
  behind a flag that is off. Objects need no collector, but getting one back needs its type, which the container no longer knows.
- `5` and `u64` 5 are one key here, and two keys in a Luau table.
- In the Luau types a map is still `BTreeMap<K, V>`, so the checker knows what is in it.
