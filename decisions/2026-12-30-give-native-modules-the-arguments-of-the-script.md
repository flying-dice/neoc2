# Give native modules the arguments of the script

Date: 2026-12-30

## Status

Proposed

## Context

A script gets its arguments as `...`, and a module that it requires does not. So an installed package cannot offer Lute's `process.args`, or a parser of the command line.
`@neoc/program` has them, but only a package that is linked into `neoc` can use that. [The ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/66) asks for a way for an installed one.

| Way | For | Against |
|---|---|---|
| **A [function of `neoc`](2026-12-29-let-native-modules-name-functions-of-neoc.md) that returns a list** | A package that wants it says so, and a host can leave it out. One name is all there is. | In Lute it is a table and no function, so `neoc` has to say what it does. |
| Two functions that count them and get one, as `@neoc/program` has | Nothing makes a list that only one is read from. | Two names for one thing, and each package writes the same loop. |
| `std::env::args` in the library | `neoc` changes nothing. | They are those of the process, with the flags of `neoc`, and of a host that is not `neoc` they say nothing of the script. |
| A setter of its own for the host | A host could give a module other arguments than the script. | Each host has to call it, and two lists can differ. |

## Decision

- **`script_arguments` is a function of `neoc`** that takes nothing and returns a new list of texts on each call. It is the first one that is `neoc`'s own, and not Lute's.
- **The list is what the host gave the script:** what it passed to `Vm::run_with_arguments`, byte for byte. In `neoc`, the first is the script's name as it was typed, and the flags of `neoc` are not there. With `Vm::run`, it is empty.
- **A VM of `vm.create` gets those of the VM that created it,** before its module loads.
- **A host offers it with `NativeOffer::SCRIPT_ARGUMENTS`,** which `ALL` has and `TASKS` does not. `neoc` offers it, and NeoCloud offers nothing.
- **A package [names it](2026-12-30-let-packages-name-what-their-library-needs.md) as `script_arguments`.**

## Consequences

- **Whoever allows a native module lets it see the arguments,** which can hold what nobody else should read. Its library could read those of the process before.
- A module in another VM has no `...`, but a package that it loads there has the arguments of the script, as `process.args` of the linked `@lute/process` has.
- An older `neoc` refuses a library that uses it with "'script_arguments' needs a newer version of neoc".
- `@neoc/program` and `@lute/process` stay as they are.
