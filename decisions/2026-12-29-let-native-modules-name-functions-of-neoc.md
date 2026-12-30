# Let native modules name functions of neoc

Date: 2026-12-29

## Status

Proposed

## Context

Lute's library schedules tasks, creates VMs, compiles sources and finds out types. It gets that from modules such as `@neoc/task`, which only a package that is linked into `neoc`
can load. [An installed package](2026-12-25-let-native-modules-only-describe-themselves.md) has no way to it, so Lute's library could never become one.
[The ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/54) asks for a public way without private names, new globals, grants that nobody gave, or the layouts of Rust and Luau.

| Way | For | Against |
|---|---|---|
| **The library names the functions, and `neoc` puts its own there** | A library still only describes itself. It needs no third symbol, and an older `neoc` already refuses it with the right error. | A package needs a library to get them, even if that does nothing else. |
| C functions of `neoc` that the library calls | Common, as in Node-API. | A library would run in the middle of Luau, with its errors and threads. Our accepted decision rules it out. |
| A public module for every script, with a permission of its own | It is easy to see, and needs no library. Three of [the consultants](../.journal/2026-12-29-consult-vm-operations-for-packages.md) prefer it. | Scripts would see something of our own. The owner has decided that they see [only what is Rust's or Lute's](2026-12-26-create-vms-as-lute-does.md). |

## Decision

- **A function with the flag `FROM_NEOC` has only a name.** When `neoc` loads the library, it puts its own function of that name into the table that the package's Luau files get. The library never calls it.
- **Each is a function of Lute 1.0.0, oddities included,** which our tests compare with Lute already. So what a name means never changes and is written down once. Other behaviour gets another name. `neoc` refuses a name that it does not know: "'spawn' needs a newer version of neoc".
- **There are nine:** what only the VM can do. The rest is Luau in the package. [Five more](2026-12-30-offer-the-other-operations-of-task-and-luau.md) came later, instead of what the second table says of them.

| Name | As in Lute | Why Luau or the library cannot do it |
|---|---|---|
| `spawn`, `defer`, `delay`, `wait` | `task` | Only the VM has the turns, and tells an error that nothing catches. A `delay` in Luau gives the script another exit status after some errors |
| `create_vm` | `vm.create` | A library has no VM |
| `compile`, `load` | `luau` | Bytecode fits only the Luau in this `neoc` |
| `resolve_module`, `type_of_module` | `luau.resolveModule`, `luau.typeofModule` | Only the VM knows its files, aliases and permissions |

- **They have the permissions and limits of the VM that they are in.** Another VM has the permissions of the script, and a VM with limits can create none.
- **A path starts at the file of whoever calls the function,** as with `require`. A package that passes `create_vm` on as it is gives its users their own paths.
- **Callbacks stay in Luau,** and so does the cleanup when a script closes a coroutine: one of the package's own waits for the library, and cancels once the script's is closed. A library's object does the same when the VM ends.

What linked packages have beyond this, and where it goes when they become installed ones:

| Today | Then |
|---|---|
| `deferSelf` and `resume` of `@neoc/task` | Luau, from `defer` and `spawn` |
| `parse`, `parseExpr` and `span` of `@neoc/luau` | The package's own library: a syntax tree needs nothing of the VM |
| `@neoc/time`, `@neoc/crypto`, `@neoc/handles` | [Objects](2026-12-29-let-native-modules-hand-over-objects.md) of the library, and Luau |
| `@neoc/requests` | Stays linked. Only NeoCloud limits requests, and it loads no libraries. A server elsewhere uses `spawn` |
| `@neoc/program`, `@neoc/stdio`, `@neoc/fs` | Not of the VM but of the program `neoc`. [#52](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/52) compares them |

## Consequences

- **Whoever allows a native module allows these too,** also what else needs the permission for `@lute/luau` or `@lute/vm`, such as to see which files there are and their types. That is no more than before: its library can do whatever a program can. The question cannot list them, because `neoc` asks before it opens the library.
- A package can hand such a function to anybody, as any other value.
- Whoever only needs `spawn` in a package without native code still uses Lute's.
- An older `neoc` refuses the whole module. If packages want to do without a name, a flag can say so later.
- A host that stops a request runs no more Luau, so the package cannot tell the library then. A function on another thread can [ask whether anybody still waits for it](2026-12-29-let-a-function-ask-whether-anybody-waits.md).
