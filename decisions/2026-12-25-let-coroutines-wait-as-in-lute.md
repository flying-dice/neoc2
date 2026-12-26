# Let coroutines wait as in Lute

Date: 2026-12-25

## Status

Proposed. [A panel of experts](../.debates/2026-12-25-waiting.md) decided what was still open, as the owner had asked. The owner has not looked at the outcome yet.
Since then the owner has asked for all that Lute does, and we ran 184 small scripts in both. What the panel had taken from the first neoc or from others, and
Lute does otherwise, now follows Lute.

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
- **Lute 1.0.0 is the reference.** We follow Lute's main branch only where that corrects something that is wrong in 1.0.0.
- **A script ends when nothing is left to do**, as in Lute, also if a coroutine still waits for something that can never happen.
- **The main part of a script is a task as any other.** If it fails, its tasks go on to their end, and so does what it left for its own.
- **A failed task ends alone.** Its error is reported at once, on stderr unless the host wants it elsewhere. `neoc` shows the lines of its stack too, and another host can.

In three things we differ from Lute on purpose:

- **After an error that nothing caught, the script has failed**, also if it was in another VM, and `neoc` exits with 1. In Lute that depends on whether something else ran after it, so a build could pass
  although half of it failed.
- **Nothing else can resume a coroutine that waits.** Whoever tries gets an error, and the wait goes on. In Lute the coroutine goes on too early, without what it waited for, and is resumed again
  when that arrives, wherever it is then. A script that wants to wake a coroutine itself lets that call `coroutine.yield`.
- **A coroutine that has ended stays dead.** One that has returned can still be deferred with arguments, and at its turn that is the same error as in Lute. But Lute gives it the arguments at once. Until its turn, Luau then
  counts it as suspended, would call the last argument as if it were its function, and drops the error if it is closed again. Here it is dead all the time, and the error always comes.

## Consequences

- If a script resumes a coroutine of its own, it gets control back as soon as that waits, not only when it yields. So an iterator made with `coroutine.wrap`
  must not wait: its next step is an error. Hiding the wait from the script would be possible, but then a `coroutine.wrap(...)()` that starts something in the background, as
  scripts for Lute do, would block.
- A metamethod, the function given to `table.sort`, and a module while it loads cannot wait. Each says so in its error.
- The futures need not be safe to share between threads. A Rust function that blocks holds up the script, unless it uses
  `tokio::task::spawn_blocking`, and nothing can stop such work once it runs.
- However a coroutine ends, one function takes away its turn, its arguments and the future that it waits for: by returning, by an error, when it is closed, or
  when something else resumed it until its end.
- A script that fails while a task waits for an hour ends after that hour, as in Lute. `exit` ends it at once. Only a limit of the host stops everything.
- We first let the error of a task end the script, as Go, Deno, Bun and Node.js do. But one bad request must not end a server, so there each task would have to
  catch its own errors.
- `coroutine.resume` and `coroutine.wrap` look whether the coroutine waits. A step of a generator takes 37 ns and not 31.
- `coroutine.resume` leaves a coroutine the turn it had from `defer` or `delay`, until it ends or waits itself. `task.spawn` and `task.resume` take that turn.
- A host that is async itself runs scripts on a thread of their own, and not with `spawn_blocking`: tokio cannot tell that from async code without a panic. Otherwise a script fails when an `async` function that it called is to start, or when all
  that is left of it waits for a time.
- Calls that do not wait cost what they did. The program grows by about 170 KB, and a run of a script by 13,000 instructions, 0.5% of the smallest one.
- Open: a hook with which a script gets the errors of its tasks, a timer that does not keep the script alive, and groups of tasks that end together. Nothing here stands in their way.
- Using all cores takes a VM for each, which is a decision of its own.
