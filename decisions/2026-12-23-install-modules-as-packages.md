# Install modules as packages

Date: 2026-12-23

## Status

Accepted

## Context

A module made from a crate has two parts: native code, which differs from system to system, and Luau types, which Luau's checker and editors read. Both
must reach people who write scripts and need no Rust.

Node.js has an established way: a package manager installs packages into the project. A package
[brings its types](https://www.typescriptlang.org/docs/handbook/declaration-files/publishing.html), and napi-rs, which makes Node.js modules from Rust,
[publishes one package for each platform](https://github.com/napi-rs/package-template), of which npm installs the one that fits.

The old neoc shipped a package manager like that, [`neoc install`](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neoc/requirements/stories/040-install-a-package-by-name.md). Its types
[came as a package too](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neoc/requirements/decisions/040-type-definitions-ship-as-a-package-a-project-installs.md), by the owner's decision.

## Decision

neoc gets a package manager in the manner of Node.js's, and its design comes from the old neoc:

- **A package is a repository with releases.** `neoc install owner/repository@v1.2.0` installs one version, and without a version the latest. There is
  no registry of our own.
- **It goes into the project**, together with what it depends on. The project's manifest names it, and the project's own scripts find it with
  `require("@name")`, by an alias in `.luaurc` that the command adds. How packages find each other is still open.
- **Native modules are built before they are published**, one for each system, each with a checksum and the package's Luau types. Installing takes the
  one for the current system. It compiles nothing, and runs nothing from the package.
- **A published version never changes.**
- **A failed install leaves the project as it was**, and an installed project runs without a network.

It is not built yet. What it means for the author of a script is in [the feature](../requirements/features/009-install-packages.feature).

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

- In a package, the module and its types always have the same version, and there is one way to get both.
- std comes with `neoc`, so only its types are installed, as Node.js does with `@types/node`. That package has the version of the `neoc` it is for. The
  two can differ after an update of `neoc`, and `neoc install` then says so. Running a script does not check it, to start fast.
- Until there is a package manager, nobody gets the types without work of their own. Our tests point the alias at the file.
- Native modules are built apart from `neoc`, so the two need an interface that stays the same between versions. Rust has none of its own, and in the
  old neoc a module fitted one version of Luau and mlua only.
- Installing a package means trusting native code from whoever published it. The old neoc asked before it loaded any. This one has no permissions yet.
- What to settle before it is built is in [the journal](../.journal/2026-12-23-the-old-package-manager.md).
- The checker only reports mistakes in scripts marked `--!strict`, or in projects that set it in `.luaurc`. Its default lets even a missing method
  pass.
- A map needs its types where it is made: `BTreeMap.new<<string, number>>()`. Without them the newer of Luau's two checkers does not know what a loop
  gives.
- For all of std the file is 1.9 MB, of which 0.1 MB is not documentation. Checking a small script takes 33 ms with it, and 5 ms with a small file.
