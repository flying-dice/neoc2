# Let coroutines wait as in Lute

Date: 2026-12-25

## Status

Proposed. [A panel of experts](../.debates/2026-12-25-waiting.md) decided what was still open, as the owner had asked. The owner has not looked at the outcome yet.
Since then the owner has asked for all that Lute does, and we ran 184 small scripts in both. What the panel had taken from the first neoc or from others, and
Lute does otherwise, now follows Lute. On 26 December the owner decided that this goes for everything, and three differences that we had kept are gone.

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
- **Lute 1.0.0 is the reference, also where its behaviour looks like a mistake.** The owner has decided that being 100% compatible with Lute goes before everything else. So `task` works inside as in Lute: what a coroutine is resumed with goes onto its
  own stack at once, it can have any number of turns, and nothing takes one away. A script that mixes these up then gets the same mixture. We follow Lute's main branch only where it has corrected 1.0.0.
- **A script ends when nothing is left to do**, as in Lute, also if a coroutine still waits for something that can never happen.
- **The main part of a script is a task as any other.** If it fails, its tasks go on to their end, and so does what it left for its own.
- **A failed task ends alone.** Its error is told at once, on stderr unless the host wants it elsewhere, with the lines of its stack in `neoc`, and in another host that asks for them. Only texts and numbers show, and not `__tostring`.
- **The script has failed only if nothing was left to do after the error.** So a build whose task fails can pass, and a script that fails right after `task.wait` exits with status 0, because the timer still counts then.
- **Something else can resume a coroutine that waits.** It goes on early, with what it was given, and once more when its wait is over, wherever it is then.
- **Closing a coroutine does not end what it waits for.** The script goes on until the time is up or the call has finished.

We stop where Lute itself reads memory that is not its own, crashes or hangs. This is all of it:

- **Below the stack of a coroutine.** If a second turn finds fewer values than it was given, Lute reads what is below them. Here the coroutine gets those that are there. `task.delay` returns such a value in Lute too, and here the coroutine, as Lute's
  type definitions say.
- **A coroutine with all 8,000 values that its stack may have** and a wait that ends. Lute writes behind the stack and crashes. Here it gets room for what it has waited for.
- **Times below 0 and NaN** never end in Lute. Here they are no time.
- **An error that nobody reads**, because the reader first waits for the end of a file that the script has open. Lute hangs if it does not fit into the pipe. Here the script goes on after 0.1 seconds, and `exit` gives up once nothing was read for 2.
- **The same for `vm.create`** is in [the decision on `vm.create`](2026-12-26-create-vms-as-lute-does.md).

A few programs differ because our Luau is newer than that of Lute 1.0.0: `task.wait` works in an `__iter` metamethod.

## Consequences

- If a script resumes a coroutine of its own, it gets control back as soon as that waits, not only when it yields. So an iterator made with `coroutine.wrap`
  must not wait: its next step is an error. Hiding the wait from the script would be possible, but then a `coroutine.wrap(...)()` that starts something in the background, as
  scripts for Lute do, would block.
- A metamethod other than `__iter`, the function given to `table.sort`, and a module while it loads cannot wait. Each is an error, but as in Lute the coroutine has its turn all the same, so the module goes on later.
- The futures need not be safe to share between threads. A Rust function that blocks holds up the script, unless it uses
  `tokio::task::spawn_blocking`, and nothing can stop such work once it runs.
- The arguments of a call of an `async` function stay in Luau until it has finished, also if its coroutine is closed or goes on before. So the call can borrow texts, and what many waiting calls take counts for the limit of the memory.
- A script that fails while a task waits for an hour ends after that hour, as in Lute. `exit` does not wait for what is left to do, only for errors that are not written yet, as above, and for what is printed, as in [the decision on other VMs](2026-12-26-create-vms-as-lute-does.md). Only a limit of the host stops everything.
- We first let the error of a task end the script, as Go, Deno, Bun and Node.js do. But one bad request must not end a server, so there each task would have to
  catch its own errors.
- `coroutine.resume`, `wrap` and `close` are Luau's own.
- A host that is async itself runs scripts on a thread of their own, and not with `spawn_blocking`: tokio cannot tell that from async code without a panic. Otherwise a script fails when an `async` function that it called is to start, or when all
  that is left of it waits for a time.
- Calls that do not wait cost what they did. The program grows by about 170 KB, and a run of a script by 13,000 instructions, 0.5% of the smallest one.
- Open: a hook with which a script gets the errors of its tasks, a timer that does not keep the script alive, and groups of tasks that end together. Nothing here stands in their way.
- Using all cores takes a VM for each, which is a decision of its own.
