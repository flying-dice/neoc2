# Install Rust's standard library as a package

Date: 2026-12-31

## Status

Proposed. The owner asked for a `neoc` without a library of its own, and for a separate, installable `neoc-std`.

It changes parts of these decisions, and leaves the rest of each as it is:

- [Commit the generated std module](2026-12-23-commit-the-generated-std-module.md): the files are in another repository now.
- [Install modules as packages](2026-12-23-install-modules-as-packages.md): std no longer comes with `neoc`, so there is no package with only its types.
- [Allow scripts modules by name](2026-12-25-allow-scripts-modules-by-name.md): there are no built-in modules, and so no list of those that need no permission.
- [Lock packages, and name them in .luaurc](2026-12-25-lock-packages-and-name-them-in-luaurc.md): `neoc` includes the installer, and no longer reserves `@rust`.

## Context

Lute's library has left `neoc` for the packages of [neoc-lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-lute). Rust's standard library was still linked into it. So it had
rights that no other package can have: a reserved alias, permissions with an `@`, and refusals that `neoc` added by hand. Whoever used only Lute, or no
library, had it all the same.

| Way | For | Against |
|---|---|---|
| **Packages in a repository of their own** | Std goes the way of any other crate, and has versions of its own. `neoc` has nothing that belongs to one library. | A project has to install it. Each part needs a permission. |
| Packages in this repository | One change can cover both. | Each is released with the other, and it is easy to give std a way of its own again. |
| Std stays linked, as an option of the build | Nothing changes for scripts. | Two kinds of `neoc`, and a script does not know which one it gets. |

## Decision

- **`neoc` links no library for scripts.** Without packages, a script has Luau and its own files.
- **[neoc-std](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std) has Rust's standard library**, for `require("std")`. `neoc` takes a name without an `@` for the alias of that name, for every package. Luau's own tools and editors need `require("@std")`. neoc-std uses the same native interface and the same installer as any package.
- **Each module directly in `std` is a native package**, such as `std-fs` and `std-net`, so that a script is allowed each by itself. `std` is Luau, and loads one only when a script uses it. So to load `std` allows nothing, and
  `std-fs` does not bring `std-net`.
- **Every native package needs a permission**, also one that only calculates. `neoc` cannot know what a library does, and a list of exceptions would belong to one library again.
- **What std must not offer to scripts is decided in its package**, with [functions left out](2026-12-30-let-a-package-leave-out-generated-functions.md). It ends the program
  [through the host](2026-12-30-let-packages-share-the-program-with-their-host.md), so that no output is lost.
- **`neoc` reserves only `@neoc`.** `@rust`, `@std` and `@lute` are names like any other.
- **`@neoc/stdio` is the permission for what `neoc` itself reads from standard input**, as for `typeofModule("-")`. It was `@rust/std/io` before. It is no module, and allows no package to read.
- **`neoc` includes the installer**, so one file is enough to install a package. Other hosts can still start `neoc-install` next to them, and say which aliases they reserve.
- **The bindgen stays here**, for any crate. Its tests use `orchard`.
- **NeoCloud does not change.** It chooses what its apps get.

## Consequences

- A project with `@rust/std` has to install packages. The optional package `rust-std` of neoc-std keeps the name `@rust/std`, but not the old permissions.
- The permissions themselves, such as `@rust/std/fs`, are gone. `neoc` does not turn them into new ones, because a permission must not go over to a package that somebody else can publish.
  [The CLI guide](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#use-the-rust-standard-library) says what to do.
- Several parts of std need several permissions, and at a terminal several questions.
- A native package runs with the rights of the process. The permission is consent to load it, [not a sandbox](2026-12-25-allow-scripts-modules-by-name.md).
- Rust's `std` and the optional `@std` of Lute want the same alias, and only one can have it. `rust-std` can be there next to Lute's `@std`, and then `require("std")` is Lute's. `@lute` has no part in this.
- A value belongs to the library that made it. So one of `std-time` is none of `std-thread`, although both are Rust's `Duration`, unless a function converts it.
- The tests here only see whether std can still be generated and built, not whether its packages work. So test neoc-std with a new `neoc` before that is released.
- **Order of release:** first the packages of neoc-std, then this `neoc`. Until they are published, a project needs a local build of them. Keep the last `neoc` with std built in, to go back.

## To check before the switch

- In an empty project, a plain script runs, and neither `require("std")` nor `require("@lute/fs")` is found.
- The `neoc` that ships installs a package with no `neoc-install` next to it, and has no code of std's bindings or of Lute's library.
- Std alone, Lute alone, and both in either order work, and removing one leaves the other. So do `rust-std` and Lute's `@std`.
- `require("std")` works without a permission, and each part fails without its own, also in another VM.
- The old names in `--allow`, `NEOC_ALLOW` and `neoc.json` allow nothing.
