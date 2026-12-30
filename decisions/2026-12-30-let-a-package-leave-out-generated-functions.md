# Let a package leave out generated functions

Date: 2026-12-30

## Status

Proposed

## Context

`module-bindgen --native` puts all of a crate into a native module that such a module can carry. Some of it should not reach scripts. The `@rust/std` that `neoc` has built in
refuses `Barrier::wait` and `Receiver::recv`, because nothing could wake the script again, and has an `exit` of its own.

A package cannot do that yet. Its Luau files can hide a function, but a script can `require` the `native` beside them. A crate in between, with `pub use shop::*`, can hide a free
function, but not a method, a constructor or a loop, since those belong to the type.

| Way | For | Against |
|---|---|---|
| **A list in the package's `Cargo.toml`** | It applies each time, whoever runs the command. Cargo already reads and checks the file. | One list is for the whole package. |
| An option of the command | It is in sight. | Without it, the command succeeds and offers everything again. |
| A list of what to offer | What an update of the crate adds stays out. | For std that would be some 1,900 names, and the ticket asks to leave out a few. |
| A function of `neoc-module` that removes a name at run time | It needs nothing from the bindgen. | `native.luau` and the report still have it. |

## Decision

- **`[package.metadata.module-bindgen]` has two tables,** `functions-left-out` and `loops-left-out`. Each entry is a path of the report with a reason. A constructor and a method are functions too.
- **The plan leaves them out,** where it already leaves out what a native module cannot carry. So the library, `native.luau` and the report agree. A type stays as long as another function takes or gives it, although scripts may then have no way to get a value.
- **It leaves out the function, and not only the name.** A type alias or a second `pub use` can offer a function under another path of the same system, and that is gone too.
- **Each entry holds on every system of the module,** or it says with `only-on` which systems have it. A path that leads nowhere on a system that the entry is for is an error, and so
  is one that leads somewhere on a system that it is not for. Then no file is written.
- **The bindgen does not look for a function of one system on another.** Each system can give it another path, and a method can have another type there. We tried to recognise it by its paths, its
  type and its place in the source. Each time there was another crate for which that failed, and the function then stayed on one system without a word. Now the author gets an error and names both paths.
- **An entry for a function that the bindgen cannot offer yet is fine.** Otherwise the function would appear with the next version of the bindgen.
- **The report counts them on their own,** apart from what a native module cannot do. It says both reasons if it could not have the function anyway.
- **A replacement is an ordinary function in the package's Luau files.** The bindgen has no part in it.

## Consequences

- A script that requires `native` itself does not find the function either. It gets `nil`, as for any name that is missing, and Luau's checker finds it before.
- A loop that is left out is an error when the script runs. The checker does not find it, since it takes a loop over any object.
- It does not find the replacement there, only in the package. A replacement of a method is not possible, since the methods of an object are in the library.
- **It is no sandbox.** Another function of the crate can do the same as one that is left out, and the author has to name both.
  The same goes for the path that a function has on another system, once `only-on` says that the first path is not there. `native.md` lists what each system offers. Whoever allows a native module still trusts all of its code.
- What an update of the crate adds is offered. It shows in the difference of the committed files.
- `--bindings` does not look at the list. A program that builds the bindings in already refuses names with a second `Module`, as `neoc` does for std.
