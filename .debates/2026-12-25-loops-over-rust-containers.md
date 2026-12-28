# 2026-12-25: how scripts use Rust's containers, and loop over them

The owner asked for it: settle what is open with a panel of experts, from what established open source projects do, in a balanced debate. The
consultants for Go, Node.js, Bun, Deno, Python and Lute got the same text, with two positions for each question and the design of today's neoc. Each
had to argue both sides from its own world, with sources, and then to vote and say what would change its mind. The outcome is in [a
decision](../decisions/2026-12-25-loop-over-rust-values-with-rusts-iterators.md).

## 1. What `for .. in map` does

**A: it runs Rust's own iterator, and a change of the map ends the loop with an error.** For it:

- Deno's and Bun's SQLite had the same problem, and both ended there: the older iterator [throws that it was
  invalidated](https://github.com/denoland/deno/blob/main/ext/node_sqlite/statement.rs). Bun [came from a loop that never
  ended](https://github.com/oven-sh/bun/pull/45304).
- Nothing is copied for a loop that ends at the first entry. `__iter` is [Luau's own way](https://rfcs.luau.org/generalized-iteration.html).
- What tolerates changes hides mistakes. Deleting each visited key of a JavaScript `FormData` [skips every second
  one](https://webidl.spec.whatwg.org/#js-iterable). Python's `dict` [only notices some
  changes](https://docs.python.org/3/library/stdtypes.html#dictionary-view-objects).

**B: it copies all entries first.** For it:

- Lute's `process.env` and goja do that, and [better-sqlite3](https://github.com/WiseLibs/better-sqlite3/blob/master/docs/api.md) says that all rows
  at once are slightly faster if you want them all.
- To delete while looping is common, and Lua allows it for the current entry. With A it is an error, which comes one step late, and never if the
  script leaves the loop first.

**Vote: A, 6 to 0.** Unless scripts often change maps in a loop, or a step from Rust to Luau turns out slower than copying.

## 2. Whether a container also gets `#map`, `map[key]` and `map[key] = value`

**A: only Rust's names.** For it:

- Where keys and methods share a place, one hides the other. [sol2](https://github.com/ThePhD/sol2/blob/develop/documentation/source/containers.rst)
  documents it, `localStorage` in Deno has it, and gopher-luar and goja chose opposite sides. With keys from outside, that is a silent mistake.
- Rust's `Index` panics if a key is missing, and `BTreeMap` has no `IndexMut`. So `nil` and the assignment would be rules of ours, and not Rust's.
- JavaScript's `Map`, `Headers` and Bun's `CookieMap` have methods only.

**B: operators too.** For it:

- Today's neoc and gopher-luar have them, and Python's users would miss them. Whoever writes Luau expects them.
- `#map` clashes with nothing, and a call `map:len()` can be told from `map["len"]`, so today's neoc has a way out.

**Vote: A, 6 to 0.** Four add that `#map` alone would do no harm, if scripts want it.

## 3. What a script can do with an iterator from Rust

**A: loop over it, and ask it for the next one.** For it:

- Go [declined its general package of adaptors](https://github.com/golang/go/issues/61898). napi-rs asks an author for `next` only.
- A function of the script that Rust calls in the middle of an iterator can fail, wait, or change the map. wasm-bindgen and Deno have paid for that.
- Adaptors written once in Luau, over any iterator, would do the same, as Python's `itertools` does.

**B: Rust's adaptors too, such as `map` and `filter`.** For it:

- JavaScript started without them and [added them later](https://github.com/tc39/proposal-iterator-helpers), with Rust as an example. The wish will
  come.

**Vote: A, 6 to 0.** Unless real scripts keep writing the same chains. Adaptors that take no function, such as `rev` and `take`, have none of these
problems.

## 4. What the Luau types say about a container

**A: `BTreeMap<K, V>` has the methods, and the table of the module has full types only for what makes one.** For it:

- TypeScript has [`Map<K, V>` beside a small `MapConstructor`](https://github.com/microsoft/TypeScript/blob/v5.9.2/src/lib/es2015.collection.d.ts),
  and rpds-py has generic stubs over one Rust class that holds anything. Lute's `Deque<T>` is generic too.
- Luau's checker then finds a wrong key and a wrong result, which the consultant for Lute tried.

**B: one type with `any` for keys and values.** For it:

- It cannot overload the checker, and Roblox types its `SharedTable` so.
- A lets a wrong `BTreeMap.get(wrong, 1)` pass, because the table says `any` for `self`.

**Vote: A, 6 to 0.** Unless the checker still gives up on real modules. Then the methods leave the table before the type stops being generic.
