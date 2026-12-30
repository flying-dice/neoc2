# Run the `async` functions of a crate in native modules

Date: 2026-12-29

## Status

Proposed

## Context

[A native module made from a crate](2026-12-29-make-native-modules-from-the-plan-of-a-crate.md) left out every `async fn`, 20 signatures of Lute among
them. A script waits for one in bindings while its other tasks go on. The interface of native modules has no futures, but it has [functions
that run on another thread and can ask whether anybody waits](2026-12-29-let-a-function-ask-whether-anybody-waits.md).

| Way | For | Against |
|---|---|---|
| A runtime for each call | Nothing is shared. | It costs threads and time for each call, and what one call opens stops working in the next. |
| A ticket, and a function that waits for it, as [the example `oven`](../crates/neoc-module/examples/oven.rs) does | A call that waits does not hold a thread for all its time. | Each function needs Luau around it, and the future must own its arguments and be `Send`. |
| A new flag of the interface for "call this when it is done" | No thread waits. | It changes the interface, and `neoc`, before anything works. |
| **A function that can ask, which waits for the future in a runtime of the library** | The interface stays as it is. The future can borrow the arguments. | A call that waits holds a thread. |

## Decision

- **An `async fn` becomes a function for `function_that_can_ask`** in the source of a native module, which calls `neoc_module::block_on` with the future.
  `neoc` runs it on one of its own threads with copies of the arguments, while the coroutine waits.
- **`block_on` is in `neoc-module`, behind the feature `async`,** so that only libraries that need it get `tokio`. Without the feature, the function is
  not in the module, and the report says which feature it needs.
- **Each library has one `tokio` runtime,** with one worker thread, for all its life. The thread of the call polls the future.
- **Every 50 ms it asks whether anybody still waits,** also before the first poll. If not, it drops the future inside of the runtime and unwinds
  without the message of a panic.
- **A function whose future is not `Send` is left out.** It may use what belongs to the thread that made it, such as Lute's open files, which are
  in a `thread_local!`. There `neoc`'s thread would find nothing. Its author marks it with a value that is not `Send` across an `await`.
  A package can carry it [by hand](2026-12-30-keep-futures-on-the-thread-of-their-script.md).
- **A function cannot give an object,** because objects stay on the thread of the script. `luau-vm` takes none in an `async` function anyway.

## Consequences

- A call that waits holds one of the 512 threads that `neoc` has for functions on other threads.
- A call that waits wakes every 50 ms.
- A function that uses state of its thread and has a `Send` future cannot be recognised. It is in the module, and does not find the state.
- A future that is not `Send` for another reason, such as an `Rc`, is left out too, although it could run.
- A script that only closes the coroutine does not cancel the call, because `neoc` still waits for it.
- A future that blocks its thread is not interrupted, and tasks that the crate has spawned go on.
- A module with such a function needs a `neoc` that knows `CAN_ASK`. An older one refuses the whole module.
- A library that uses the feature has a thread of its runtime from the first call until the process ends.
