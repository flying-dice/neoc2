# 2026-12-23: objects, integers and types for std, tried out

Prototypes in an isolate, thrown away. Luau 0.751.

- **Objects.** 6 lines of `unsafe` in a core, none in what a bindgen would write. rustc refused an iterator that leaves its closure, one that borrows
  from something else, and a change through a shared loan. The first version refused to change a map with a live iterator: then `insert` failed after
  a loop that was left with `break`. The second ends the loan. Both are clean under valgrind. Not tried: inside a VM, and with collection in the
  middle of a call.
- **64-bit integers** as tagged light userdata: arithmetic, order, text and table keys work. `==` with a number is false; `<` with one raises, as Luau
  compares types first. All tags share one metatable. A loop of calls: number 8.8 ns, `u64` 10.3 ns, boxed 16.7 ns for each.
- **Creating 3,000 functions** takes 0.5 ms and 439 KB for each VM; on first use 0.06 ms and 19 KB. But `pairs` ignores `__iter`, so it cannot list
  what is not there yet. Start with all at `require`, and measure again with the real module.
- **Types.** The checker finds `@rust/std` through an alias in `.luaurc`. In strict mode it reports a missing method, a refused function, and a `u64`
  compared with a number by `==` or `<`. In its default mode it reported no missing method, no refused function and no `==`.
- `BTreeMap.new()` gives a map of `unknown` in the new solver, even with an annotation; `new<<string, number>>()` works, and runs. The old solver
  takes the annotation, but not `read` fields.
- luau-lsp was read, not run. It expands `~` in an alias; Luau's own `luau-analyze` does not.
