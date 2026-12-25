# Let coroutines wait as in Lute

Date: 2026-12-25

## Status

Proposed

Adds waiting to [one thread first](2026-12-23-run-on-one-thread-first.md), which left it for later.

## Context

A script should wait for several things together, such as files, timers and the network, and Rust developers have `async` functions to offer. Projects written for
Lute expect its `task`. [We compared](../.journal/2026-12-25-consult-waiting.md) Lute with Go, Deno, Bun, Node.js and Python.

## Decision

- **A task is a Luau coroutine**, and its functions are those of Lute's `task`. Whatever waits suspends its coroutine, as in Lute.
- **One thread owns the VM and the schedule.** Nothing interrupts a task, so no other changes a value until it waits, or starts or resumes one itself. There are no locks.
- **An `async` Rust function is offered as it is.** It runs on the same thread, on tokio, which starts when a script first has to wait.
- **A call of such a function always lets others go on**, also if its result is there at once. So whether they do never depends on how fast it was. Those that wait for
  results go on in the order in which these arrive.
- **A script ends when nothing is left to do.** If its main coroutine still waits then, for something that can never happen, that is an error.
- **An error that nothing catches ends the whole script**, whichever task it is in. This differs from Lute, which prints it and goes on. Go, Deno, Bun and
  Node.js do as we do: a script that has lost a part of its work must not end as if all were well.

## Consequences

- If a script resumes a coroutine of its own, it gets control back as soon as that waits, not only when it yields. So an iterator made with `coroutine.wrap`
  must not wait. Hiding the wait from the script would be possible, but then a `coroutine.wrap(...)()` that starts something in the background, as
  scripts for Lute do, would block.
- A metamethod, the function given to `table.sort`, and a module while it loads cannot wait. Each says so in its error.
- The futures need not be safe to share between threads. A Rust function that blocks holds up the script, unless it uses
  `tokio::task::spawn_blocking`, and nothing can stop such work once it runs.
- Cancelling a coroutine drops the future that it waits for.
- When a script fails, the coroutine that failed still runs what it left for its end, until that waits. One that started it with `task.spawn` goes on until
  it waits or ends too: an error must not come up in the middle of code that did nothing wrong. All others just stop, and what they left for their end does not run.
  Go, Deno, Bun and Node.js do the same. We first closed the others one by one, but what they run then can start, resume and wait for more, without an end.
- `coroutine.resume` leaves a coroutine the turn it had from `defer` or `delay`, until it ends or waits itself. `task.spawn` and `task.resume` take that turn.
- A host that is async itself runs scripts on another thread, such as with `spawn_blocking`. Otherwise a script fails when an `async` function that it called is to start, or when all
  that is left of it waits for a time.
- Calls that do not wait cost what they did. The program grows by about 170 KB, and a run of a script by 13,000 instructions, 0.5% of the smallest one.
- Open: a timer that does not keep the script alive, and groups of tasks that end together. Nothing here stands in their way.
- Using all cores takes a VM for each, which is a decision of its own.
