# Let a host choose what it offers to native modules

Date: 2026-12-29

## Status

Proposed

## Context

[A native module can name nine functions of `neoc`](2026-12-29-let-native-modules-name-functions-of-neoc.md). The loader found each by its name in one `match`, which refers to all nine.
So every program that can load a native module linked all of them, whether a module asks for them or not. [The ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/59) found the type checker of Luau in a host that has nothing installed.
`cargo tree` does not show this, because the type checker is in `luau-sys`, which every host needs.

What each function adds to a host with only the VM, the loader and the disk, on Linux x86-64 with Rust 1.100.0 and our release profile:

| The host offers | Bytes | More than nothing |
|---|---:|---:|
| nothing | 3,646,672 | |
| `spawn` | 3,647,976 | 1,304 |
| `spawn`, `defer`, `delay`, `wait` | 3,653,680 | 7,008 |
| `load` | 3,652,088 | 5,416 |
| `compile` | 3,666,032 | 19,360 |
| `resolve_module` | 3,669,656 | 22,984 |
| `create_vm` | 3,718,544 | 71,872 |
| `type_of_module` | 9,404,352 | 5,757,680 |
| all nine | 9,502,032 | 5,855,360 |

The same host was 9,500,104 bytes before this.

| Way | For | Against |
|---|---|---|
| **The host names what it offers, as constants** | The linker drops the rest. The host's code says what it has. It is how Lua's own hosts choose libraries, with `luaL_requiref` instead of `luaL_openlibs`. | A host that forgets it offers nothing. |
| Features of Cargo | They also leave out the compiling. | Cargo joins the features of all that is built together, so a small host next to `neoc` in one workspace would get everything again. |
| The type checker in a library of its own, which `neoc` opens when it is needed | One small program could do everything. | One more file to install, check and keep at the same version, and `neoc` is one file today. |
| The type checker in the package that wants it | Only who uses it pays. | See below: it cannot do the same through today's interface. |

## Decision

- **A host calls `Vm::offer_to_native_modules` with the functions that it has.** Each is a constant of `NativeOffer`, and only `NativeOffer::ALL` refers to all of them.
- **Without that call there are none.** Then a small host is small unless it says otherwise, and not the other way round.
- **`neoc` offers all nine,** also in the VMs of `vm.create`. NeoCloud offers none: it loads only its own library for SQLx, which asks for none.
- **A module that asks for one that is missing does not load.** `require` raises "'type_of_module' is not offered by this program" before the package's Luau files get anything. "Needs a newer version of neoc" stays the error for a name that the program does not know, since an update helps only there.
- **The interface of native modules does not change.** No library has to be built again.
- **A test looks at the symbols** of three hosts that differ only in what they offer.

## The type checker in a package

A package could link `Luau.Analysis` itself, and give it sources that its Luau files have found with `resolve_module`. It would not be `typeofModule` of Lute, because through today's interface:

- a library cannot ask for the source of a module in the middle of the check, so the package has to find all of them before
- `resolve_module` does not find modules that are no files, such as those of `@lute` and `@std`, so their types are missing
- the memory of the checker does not count for the limit of the script, and its time limit does not end the check
- a function has no result that is a tree of types, so it has to go over as text or as objects

A callback into `neoc` for the first would change what [the owner has accepted](2026-12-25-let-native-modules-only-describe-themselves.md): a module never calls `neoc`. So nothing of the interface changes for this now. A package that only wants the types of one source needs none of this. We have not tried it.

## Consequences

- One file of a program has one set of functions, whatever is installed later. A package that needs `type_of_module` needs a host that has it, and learns it when it is loaded, not when it is installed.
- **The host of a runtime without Lute has to choose:** without `type_of_module`, an installed Lute cannot offer `luau.typeofModule` as it is. With it, every user pays 5.8 MB.
- The compiler and the code generator stay in every host, because `neoc` compiles each script itself.
