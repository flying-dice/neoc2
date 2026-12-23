# Ship Luau types as a file that require finds

Date: 2026-12-23

## Status

Proposed

## Context

Luau's checker and [luau-lsp](https://github.com/JohnnyMorganz/luau-lsp), the language server for editors, can learn about a module in two ways. A
definitions file declares globals, and each editor has to be told about it. A Luau file with types is found through `require`, by an alias in the
project's `.luaurc`.

Lute does the second: [`lute setup`](https://github.com/luau-lang/lute/blob/primary/docs/cli/setup.md) writes them to the user's folder, and an alias
points there through `~`. luau-lsp understands that, but Luau's own `luau-analyze` does not.

## Decision

The bindgen prints one file of Luau types for each crate, from the plan that the bindings come from. For std it is built into `neoc`.

`neoc setup` writes it to `.neoc/types/` in the project, which git ignores, and adds the alias `@rust` to the project's `.luaurc`. Every tool finds
the types then, with nothing more to set. Running a script needs neither.

| In Rust | In the types |
|---|---|
| `Option<T>` | `T?` |
| `Result<T, E>` | `T`, and the documentation says that it can fail, since Luau's types have no word for errors |
| `BTreeMap<K, V>` | `BTreeMap<K, V>`, with its methods, and what a loop over it gives |
| documentation | a comment above the function, which editors show |
| refused items | not there, so the checker reports them; the report has the reason |

A test compares the plan, the module and the types: the same functions, arguments and results.

## Consequences

- The author of a script runs one command for each project. After an update of `neoc` the types are old until it runs again, so `neoc` has to say so.
- The checker only reports mistakes in scripts marked `--!strict`, or in projects that set it in `.luaurc`. Its default lets even a missing method
  pass.
- A map needs its types where it is made: `BTreeMap.new<<string, number>>()`. Without them the newer of Luau's two checkers does not know what a loop
  gives.
- Whoever checks out the project runs `neoc setup` too, since git does not have the types.
- With all of std the file is 1.9 MB, of which 0.1 MB is not documentation. Checking a small script takes 33 ms with it, and 5 ms with a small file.
