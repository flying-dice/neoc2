# Let coroutines wait as in Lute

Date: 2026-12-25

## Status

Proposed. [A panel of experts](../.debates/2026-12-25-waiting.md) decided what was still open, as the owner had asked. The owner has not looked at the outcome yet.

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
- **Nothing else can resume a coroutine that waits.** Whoever tries gets an error, and the wait goes on. A script that wants to wake a coroutine itself lets that call `coroutine.yield`.
- **A failed task ends alone.** As in the first neoc, its error is reported at once, on stderr unless the host wants it elsewhere, the others go on, and the
  script has failed when it ends. An error that the script itself does not catch ends everything. If a task has resumed the script's main coroutine by then, it goes on until it waits. In Lute a script can still count as a success when a task has failed.
- **Where Lute and we could differ otherwise, we do as the first neoc does.** Its scenarios for `@lute/task` pass here, but for those that need `@lute/time`, and two texts of
  errors that begin with the name of a file. Only a coroutine that something else resumes while it waits is another matter: in the first neoc it goes on waiting without a word.

## Consequences

- If a script resumes a coroutine of its own, it gets control back as soon as that waits, not only when it yields. So an iterator made with `coroutine.wrap`
  must not wait: its next step is an error. Hiding the wait from the script would be possible, but then a `coroutine.wrap(...)()` that starts something in the background, as
  scripts for Lute do, would block.
- A metamethod, the function given to `table.sort`, and a module while it loads cannot wait. Each says so in its error.
- The futures need not be safe to share between threads. A Rust function that blocks holds up the script, unless it uses
  `tokio::task::spawn_blocking`, and nothing can stop such work once it runs.
- However a coroutine ends, one function takes away its turn, its arguments and the future that it waits for: by returning, by an error, when it is closed, or
  when something else resumed it until its end. When that coroutine is the script, the script goes on to a cleanup phase, which keeps the first error.
- When a script fails, it still runs what it left for its end, until that waits. Its tasks just stop, and what they left for their end does not run.
  Go, Deno, Bun and Node.js do the same. We first closed the others one by one, but what they run then can start, resume and wait for more, without an end.
- We first let the error of a task end the script, as Go, Deno, Bun and Node.js do. But one bad request must not end a server, so there each task would have to
  catch its own errors.
- `coroutine.resume` and `coroutine.wrap` look whether the coroutine waits. A step of a generator takes 37 ns and not 31.
- `coroutine.resume` leaves a coroutine the turn it had from `defer` or `delay`, until it ends or waits itself. `task.spawn` and `task.resume` take that turn.
- A host that is async itself runs scripts on a thread of their own, and not with `spawn_blocking`: tokio cannot tell that from async code without a panic. Otherwise a script fails when an `async` function that it called is to start, or when all
  that is left of it waits for a time.
- Calls that do not wait cost what they did. The program grows by about 170 KB, and a run of a script by 13,000 instructions, 0.5% of the smallest one.
- Open: a hook with which a script gets the errors of its tasks, a timer that does not keep the script alive, and groups of tasks that end together. Nothing here stands in their way.
- Using all cores takes a VM for each, which is a decision of its own.
