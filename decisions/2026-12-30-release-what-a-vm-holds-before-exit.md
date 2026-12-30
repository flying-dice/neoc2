# Release what a VM holds before exit

Date: 2026-12-30

## Status

Proposed

## Context

A native package can keep something open for one VM, such as a file or the writing end of a pipe. Somebody can wait for it to be closed: another VM, or the reader of a program that reads it
to the end. So it has to be closed before the host waits for anything.

After a normal end, or an error of the script, that is so already: `neoc` closes the VM, which frees its [objects](2026-12-29-let-native-modules-hand-over-objects.md) on its thread, before it waits for other VMs. But `exit` closes no VM
and frees nothing. A library cannot help itself, because it does not know that the program ends, also not when [another package](2026-12-30-let-packages-share-the-program-with-their-host.md) ends it.

| Way | For | Against |
|---|---|---|
| **An optional symbol of the library, which the host calls in `exit` on the thread of the VM** | Nothing that exists changes. The library says what to close. | A library must have it. |
| Objects only | No code. | Nothing frees an object at `exit`. |
| The flush hook | It exists. | It runs on another thread, where it cannot close what belongs to the thread of the VM. It also runs at a question, after which the script goes on. |
| `neoc` frees all objects at `exit` | Nothing for a library to do. | It would run destructors of libraries that are there already, which are not run today and can wait. |
| `neoc` closes the VM at `exit` | As at a normal end. | Luau is still running in it. |

## Decision

- **A library can have one more symbol, `neoc_module_release_v1`.** It lets go of what the library has open for the VM of the calling thread. `export!(module, release: function)` makes it,
  also with `flush`.
- **The host calls it only when a VM runs no more Luau because the program ends by `exit`:** on the thread of that VM, after what was printed is out and before the host waits for anything.
  It can be called several times, and on a thread that never used the library. Not before a question, and not at a normal end, where Luau frees the objects first.
- **A hook must not wait, unwind or call `neoc`,** and must not touch what other threads have, whose VMs still run. `export!` catches a panic of the author's function.
- **`luau-vm` has the generic parts:** the list of the hooks, `release_native_libraries`, and `end_program`, which calls it before the flush hooks. A host that waits for something before it ends
  the program calls it first. `neoc` does that before it waits for its errors to be written, as it does for the files of `@lute/fs`.

Nothing that exists changes:

| Library | `neoc` | What happens |
|---|---|---|
| without the symbol | with this change | As before. |
| with the symbol | older | As before: that `neoc` does not look for the symbol. What the library has open ends with the process. |
| with the symbol | with this change | `exit` closes it before the host waits. |

## Consequences

- A hook that does not return holds up `exit`.
- A signal, a reader of stdout that is gone, or an abort calls nothing.
- What a function still holds on another thread is not closed.
- What other VMs have open ends with the process, as they do.
