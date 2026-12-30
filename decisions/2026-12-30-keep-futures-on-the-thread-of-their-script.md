# Keep futures on the thread of their script

Date: 2026-12-30

## Status

Proposed

## Context

[Generated native modules](2026-12-29-run-async-functions-of-a-crate-in-native-modules.md) run an `async fn` on a thread of `neoc`, and leave out each whose future is
not `Send`. Eight signatures of Lute are out for that: they find their file, socket, server or program in a `thread_local!`.
[The ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/61) asks which of them the interface can carry as it is.

| Way | For | Against |
|---|---|---|
| Handles that all threads can use | The bindgen could take the functions as they are. | It changes `lute`, and any script could then use the number of another VM's file. |
| All such futures on one thread of the library | They could be polled while the script is busy. | The state is then apart from what the script's thread calls directly, such as `take_changes`, and all VMs share it. |
| A new flag: `neoc` polls a future of the library | Each call needs no Luau and no thread that waits. | It changes the interface, and is the missing "call this when it is done" of [an earlier decision](2026-12-29-keep-native-resources-open-across-waits.md). |
| **An object that keeps the future, and a function that waits for its wake** | The interface stays as it is, and the future on its thread. | The author has to write it. A wait takes a thread. |

## Decision

A package does it by hand, as the example [`hive`](../crates/neoc-module/examples/hive.rs) does. `neoc`, `neoc-module` and `module-bindgen` stay as they are.

- **Each call is an object that has the future.** [Objects never leave the thread of their VM](2026-12-29-let-native-modules-hand-over-objects.md), so the future is made,
  polled and dropped there, inside of the library's runtime. Nothing makes it `Send`.
- **Only a flag goes to another thread.** The waker of the future sets it, and `wait` finds it by a ticket, half a second at most. It has nothing of the VM or the future.
- **The flag is cleared before each poll, and never by `wait`.** So a wake between the two is not lost.
- **A Luau file joins the two:** it polls, waits, and polls again. The other tasks go on during each wait. It does so in a coroutine of its own, as
  [`nursery`](../crates/neoc-module/examples/nursery.luau) does: then nobody can resume it early, and it cancels the call once the script has closed the coroutine that waits.
- **A handle is an object too,** and not the number from the crate. No script can guess one or give it to another VM, also if both VMs are on one thread. Freeing it closes what it stands for.

| What happens | The future | The handle |
|---|---|---|
| The script cancels a `gather` | is dropped at once | stays open |
| The script cancels an `open` or a `close` | is dropped at once | is closed. A `close` has the handle from its start, also if nobody has polled it. |
| The script closes the handle | ends with an error, and who waits is woken | is closed once |
| A coroutine is closed | is dropped once the round that waits is over | as for a cancel |
| A request is stopped, so no Luau of it runs | stands still until the collector or the end of the VM drops it | stays open while something holds it |
| A limit ends the script, or the VM ends | is dropped with the VM | is closed once, with the VM |

That a canceled call leaves its handle usable is so because `gather` takes nothing out of the hive. Not every crate is like that, as Lute shows.

## What this means for Lute

This is from reading the functions. None of them has run in a native module yet, which is for
[the ticket on packages](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/52). **None of the eight needs a new interface:**

| Function | The object with the handle | What the adapter has to do |
|---|---|---|
| `fs.read`, `fs.write`, `fs.close` | A file, which holds the `Opened` of `fs::open` | Never call `take`: `Opened` then closes the file when it is dropped. `write` gets a copy of the text. |
| `fs.has_changes` | The `WatchGroup` | Poll inside of the runtime, because it starts a task. |
| `net_client.wait_for_connection`, `net_client.next_event` | A socket | See below. |
| `net_server.next_event` | A server | See below. The event is a table or an object. |
| `process.finish` | A program | See below. |

- **Three futures take what the handle stands for.** Both `next_event` have the queue of events, and `finish` has the program, from their first poll. To drop one loses the queue, so that each later call fails, or ends
  the program. So the object of the handle has to keep such a future, and not the object of the call. To cancel a call then only ends the wait, and the next call goes on with the same future.
- **Once `finish` was polled, the package has to poll it to its end,** also if nobody waits any more, and keep the result for the next call. On Unix, programs that have ended wait for each other in the order of their start, so
  one whose future stands still can hold up all later ones of the thread.
- **To free a program that `finish` was never polled for,** poll it once and drop it. Before that poll, the program is not in the future and would go on.
- **To free a socket, `close` is not enough:** it does nothing while the socket still connects. Poll `wait_for_connection` once if nobody has, then `next_event` until it says `close` or `failed`. If it says `open`, call `close`
  again, or the other side can keep the socket open for ever. Where nothing can poll any more, poll `next_event` until it has nothing, and drop it.
  The connection ends once nobody has its queue.
- **To free a server,** call `close`, and then do the same with its `next_event`, until it says `end`.
- **Without the last event, something stays until the thread ends:** the entry of the socket or server in its `thread_local!`, and those of the connections of a server. An entry of a connected socket also keeps the descriptor of the
  system, so a script that forgets many can run out of them. So go on to the last event wherever Luau still runs. For the collector and the end of a VM, `lute` needs a function that removes the entries. It is no matter of the interface.
- **All functions that share a handle must be in one library.** Each library has its own copy of a crate, and so its own `thread_local!`s. A generated module exports
  itself, so nothing can be added to it: the adapter also has to offer `connect`, `send`, `take_changes` and so on by hand.
- **The order in which results come can differ** from that of the bindings, which count turns of `neoc`'s runtime. A test has to compare them.

## Consequences

- A future moves on only in turns of the script. A busy script delays it, as it does in the bindings.
- Each wait holds one of the 512 threads of the process. A short call takes one wait and two polls, and a long one another of each for each half second.
- If a script only closes the coroutine, `neoc` still waits for the round that runs. That is half a second at most once it has a thread, and longer if all are taken or the script is busy.
- What stands still counts for the limit of calls of its handle until it is dropped.
- A poll holds up the script. A future that blocks its thread holds up everything.
- If many packages need this, the object, the flag and `wait` could move into `neoc-module`, behind its feature `async`. That needs no change to the binary interface either.
