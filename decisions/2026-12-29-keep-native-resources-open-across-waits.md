# Keep native resources open across waits

Date: 2026-12-29

## Status

Proposed

## Context

An [object of a native module](2026-12-29-let-native-modules-hand-over-objects.md) never leaves the thread of its VM, so a slow method holds up the whole script. A function on
another thread holds up nobody, but it takes and returns only plain data. A package with a connection needs both: something that stays open, and
operations on it that wait. [The ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/49) asks what is possible before the interface grows.

[The consultants](../.journal/2026-12-29-consult-resources-across-waits.md) found no mistake in who owns what. Their objection is that `neoc` does not tell a library when it stops a script.

| Way | For | Against |
|---|---|---|
| **An object that starts, and a function that waits for a ticket** | It works with the interface as it is. No object goes to another thread. | The author has to write it. A wait takes a thread, for a round at a time. A stopped script does not cancel its operation. |
| A share of the object for each call on another thread | One call for one operation. | Authors promise thread safety that `neoc` cannot check. A stopped script does not cancel its operation either. |
| A call that is started with a function to call when it is done | No thread waits, and `neoc` can cancel it. | It changes the interface, and how things run at the same time is settled in milestone M4. |

## Decision

Packages do it as the example [`oven`](../crates/neoc-module/examples/oven.rs) does, and the interface stays as it is.

- **The library has one async runtime for the process.** The resource lives in it. A runtime for each call would end the resource with the first call.
- **The object is only a handle.** A method starts an operation, does not wait, and returns a ticket: a text that nobody can guess.
- **A function on another thread waits for the ticket,** for half a second at most once it runs, and says if there is no result yet. So it never has an object.
- **A Luau file joins the two.** It asks again until there is a result, holds the object meanwhile, and calls the script's callbacks itself. So a library needs no way into Luau.
- **Freeing the object ends its operations** at once: from then on none of them can succeed, and who waits gets an error. The runtime closes the resource a moment later, and nobody waits for that. This is the same for a close, the collector and the end of the VM.
- **To stop a script is not to cancel its work.** The operation goes on until it is done, until its own time limit, or until the object is freed. Nobody gets its
  result. A script that wants to end an operation cancels it.

| What happens | The script | The operation | The resource |
|---|---|---|---|
| It is done, or fails | gets the result or the error | is over | stays open |
| The script cancels it | who waits gets an error | ends at its next wait | stays open |
| Its own time limit | gets an error | ends at its next wait | stays open |
| A coroutine is closed, or a request is stopped | runs no more of it | goes on | stays open, until the object is freed |
| The object is closed or collected | who waits gets an error | ends at its next wait | is closed once |
| The VM ends | is over | ends at its next wait | is closed once |
| The process ends | is over | is over | the system takes it back |

## What the interface lacks

This decision adds nothing of it. In this order, by what authors cannot make themselves:

1. **"Nobody waits for this call any more".** `neoc` knows when it drops a call, and the library does not. It must be safe before the call starts and after it is over, and reach a function that waits.
   Since then, such a function can [ask](2026-12-29-let-a-function-ask-whether-anybody-waits.md).
2. **A call that is started, with a function to call when it is done.** Then no thread waits, and there are no rounds. It must be called exactly once, from any thread, also after the
   VM has ended. It needs the first one too.

These two would be flags of a function with another type of `call`, which [the interface](../crates/neoc-module/src/interface.rs) has room for.
Callbacks and child VMs need nothing: Luau calls a callback, and each VM opens what it needs. An object cannot go to another VM.

## Consequences

- An operation that a stopped request has left can still change something, such as write to a database. If the resource is shared by requests, the next ones wait for it. A short time limit for each operation keeps that small.
- Each wait holds one of the 512 threads of the process, and takes one again each half second.
- Once a request is stopped, a wait that runs gives its thread back within half a second, and one that has no thread yet is dropped. If a script only closes the coroutine, `neoc` still
  makes the call before the script ends. That takes longer than half a second if all threads are taken, and as long as they are.
- The collector does not know how large a resource is, so a script has to close it. The time limit and the number of operations only limit what is running.
- A ticket is plain data. Whoever has it can fetch the result, also in another VM, so a package keeps it to itself.
- A result that nobody fetches for ten seconds makes room for the next operation, and is lost then. So a script that is busy for longer can lose one.
