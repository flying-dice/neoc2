# Install modules as packages

Date: 2026-12-23

## Status

Accepted

## Context

A module made from a crate has two parts: native code, which differs from system to system, and Luau types, which Luau's checker and editors read. Both
must reach people who write scripts and need no Rust.

Node.js has an established way. A package manager installs packages into the project. A package can name the
[systems and processors](https://docs.npmjs.com/cli/v11/configuring-npm/package-json) it is for, and is
[advised to bring its types](https://www.typescriptlang.org/docs/handbook/declaration-files/publishing.html). napi-rs, which makes Node.js modules from
Rust, [publishes one package for each platform](https://github.com/napi-rs/package-template), and npm installs the one that fits.

We first proposed a command, `neoc setup`, that writes the types of std into a project. The owner turned it down: it would be a
second way beside packages.

## Decision

neoc gets a package manager in the manner of Node.js's. It installs packages from repositories into the project. A package made from a crate brings the
native module for the current system, and its Luau types.

The types are a file of Luau, which the [bindgen](../requirements/MODULE-BINDGEN.md) prints for each crate from the plan that the bindings come from. The
checker finds it through `require`, as it finds any module: by an alias in the project's `.luaurc`. So does
[luau-lsp](https://github.com/JohnnyMorganz/luau-lsp), the language server for editors.

| In Rust | In the types |
|---|---|
| `Option<T>` | `T?` |
| `Result<T, E>` | `T`, and the documentation says that it can fail, since Luau's types have no word for errors |
| `BTreeMap<K, V>` | `BTreeMap<K, V>`, with its methods, and what a loop over it gives |
| documentation | a comment above the function, which editors show |
| refused items | not there, so the checker reports them; the report has the reason |

A test compares the plan, the module and the types: the same functions, arguments and results.

## Consequences

- A module and its types always have the same version, and there is one way to get both.
- std comes with `neoc`, so only its types are installed. Node.js does the same with `@types/node`.
- Until there is a package manager, nobody gets the types without work of their own. Our tests point the alias at the file.
- Native modules are built apart from `neoc`, so the two need an interface that stays the same between versions. Rust has none of its own.
- Installing a package means trusting native code from whoever published it.
- Still open, for a round with the consultants before it is built: that interface, where packages are kept, what a package says about itself, and how
  a project keeps its versions.
- The checker only reports mistakes in scripts marked `--!strict`, or in projects that set it in `.luaurc`. Its default lets even a missing method
  pass.
- A map needs its types where it is made: `BTreeMap.new<<string, number>>()`. Without them the newer of Luau's two checkers does not know what a loop
  gives.
- For all of std the file is 1.9 MB, of which 0.1 MB is not documentation. Checking a small script takes 33 ms with it, and 5 ms with a small file.
