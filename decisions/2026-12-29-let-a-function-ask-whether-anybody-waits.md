# Let a function ask whether anybody waits

Date: 2026-12-29

## Status

Proposed

## Context

A native function on another thread goes on after a limit has stopped its request or script. Nobody gets its result, and no Luau runs any more that could cancel it.
`neoc` knows when it drops the call, and the library does not. That was [the first gap](2026-12-29-keep-native-resources-open-across-waits.md) in the interface, and
[the ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/54) asks to close it.

| Way | For | Against |
|---|---|---|
| **A number that `neoc` changes and the function reads** | The library still calls nothing of `neoc`. There is nothing to register, and nothing that runs at a bad moment. | A function that blocks in the system does not see it before it is back. |
| A function of `neoc` that the library calls to ask | It could tell more later. | It breaks [what the owner has accepted](2026-12-25-let-native-modules-only-describe-themselves.md): a module never calls `neoc`. |
| A function of the library that `neoc` calls when it drops the call | It can wake what blocks. | It can run while the call starts or returns, on another thread. None of [the six consultants](../.journal/2026-12-29-consult-vm-operations-for-packages.md) wants it. |

## Decision

- **A function with the flags `ON_THREAD` and `CAN_ASK` gets one more argument, before the others:** a pointer to a number, which is 0 while somebody waits, and 1 once `neoc` has dropped the call. It never goes back.
- **The library only reads it,** as an atomic, from any of its threads, until the function returns. In Rust that is `waiting.is_over()`, and the compiler rejects code that keeps `waiting` for longer.
- **It says that `neoc` has dropped the call,** and nothing about why:

| What happens | The function hears it |
|---|---|
| A limit stops the request that called it | yes |
| A limit or the host ends the script, or its VM is gone | yes |
| A module calls it and then fails, while `vm.create` loads it | yes |
| The script only closes the coroutine that waits, or that of the request | no: `neoc` keeps the call until it returns |
| Another coroutine of the script made the call, and not the stopped request | no: that one still waits |
| It runs in a VM from `vm.create`, and only the caller of that VM has stopped waiting | no |
| `exit` | no: the process ends |

- **`neoc` refuses `CAN_ASK` without `ON_THREAD`,** because a call that holds up the script is never dropped while it runs.

## Consequences

- The function has to ask, between steps that end on their own. For a socket or a lock, it waits with a time limit and asks after each.
- An answer of 0 can be out of date at once. So a function that asks can still finish what nobody wants, and what it has changed stays changed.
- A limit stops a request only when the script lets go of the thread. A busy script delays it.
- For a coroutine that a script closes, the package cancels in Luau, as [`nursery`](../crates/neoc-module/examples/nursery.luau) does.
- An older `neoc` refuses the whole library, although it may know all its kinds. So the flags of a library count for the oldest `neoc` that it needs, too.
- The number cannot get a neighbour later: whoever wants to be told more needs another flag.
- "Call this when it is done", which frees the thread of a call that waits, is still missing. It is another flag, too.
