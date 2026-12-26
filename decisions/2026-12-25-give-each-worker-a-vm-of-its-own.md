# Give each worker a VM of its own

Date: 2026-12-25

## Status

Proposed. [A panel of experts](../.debates/2026-12-25-workers.md) decided what was still open, as the owner had asked. The owner then reviewed the architecture and asked for
what is now below about limits that all workers share, about the end of a worker, and for one owner of the end of a run. The rest still waits for the owner.

Answers what [one thread first](2026-12-23-run-on-one-thread-first.md) left open about many threads. Builds on [coroutines that wait](2026-12-25-let-coroutines-wait-as-in-lute.md).

## Context

Heavy work should use all cores. Luau has no way to run two threads in one VM. Lute has `vm.create(path)`: it runs a module in another VM on
another thread, and gives the script its functions.

## Decision

- **Scripts get Lute's `vm.create`.** A worker is one VM on a thread of its own, which never moves to another. A second, small thread waits for its end. A script picks how many it wants.
- **The VMs of a script and its workers share no values.** Arguments and results are copied: `nil`, booleans, numbers, `u64`, `i64`, texts, and tables of these without their metatables, and
  not frozen. A table that is there twice, or inside itself, arrives that way. Anything else is an error.
- **A script and all of its workers have one scope**, those that its workers start included. It belongs to the VM of the script and has:
  - how many workers there can be. A worker counts until its thread has ended, even if the script has long been over.
  - one budget for all copies on their way: arguments, results, errors, and what a new worker gets and tells. Room is taken before the memory is allocated, and given back when the copy is gone. Nobody
    waits for room, because who would give it back can be the one who asks: without room, the call is an error.
  - who is still there. So everybody can be stopped without room for a message, and what is stopped can start no other.
- **All that crosses between two VMs goes in one type**, `Copied`, which has its room in the budget inside: also names, paths and errors. The messages in
  `worker/message.rs` hold nothing else that can be of any size. Reviews had found one text after the other that went past the budget.
- **The host sets both limits**, with `Vm::add_workers`. They are apart from the limits for time and memory, which each VM has for itself. None of
  them says how much memory the process needs: a native library allocates what it likes.
- **A call waits as any async function does**, and gets exactly one answer: the results, the error, or why no other answer can come: the worker cancelled it, forgot it or has ended.
- **Each run has one owner of its end**, `RunEnd`. It only says when to stop: when nothing is left to run, for a limit, or because something else ended it, and the first of these counts. Those of a script and
  its workers form a tree, so the end of one reaches all below it at once, and a host can put its own above them, as `neoc` does for `exit`. Whatever holds up a script waits with it: for a worker to be ready or to end, for a free worker slot, for
  the next event, for a permission. What such a wait brings after the end is not used.
  Luau itself looks for the end at each call and turn of a loop, and one function looks for it before Rust has any part of a script go on. A lint refuses the other ways to wait. What no lint can see is listed in `run_end.rs`, with what ends it. Reviews had found one wait after the
  other that did not hear of an end.
- **How the run went is said in one other place**, `Outcome`, which a script shares with all of its workers: the first error that ended one, and whether a task has failed. A worker that fails notes that there, and then ends the run
  of the script. Of several errors the host gets the first of these: that of a limit, that of the script, that of a worker, and that a task has failed.
- **An error of the script is not the end yet.** What it has left for its end still runs, and the time limit goes on for that.
- **The end of a script stops all of its workers**, whatever they are doing, and waits for them, 5 seconds at most for all together. Only one in
  something that nothing can stop takes longer: a function of Rust, one of Luau's own that takes long, or compiling its module. Nobody takes its results any more, but it stays a worker until its thread has ended: `Vm::count_workers` counts it, and
  `Vm::wait_for_workers` waits for it.
- **In `neoc`, workers have the permissions of their script**, and share the answers that people give at the terminal. While neoc asks there, all other
  threads wait before they print, so that none can write over the question.
- **A worker that nothing can call any more ends** when it has nothing left to do, once Luau has collected everything that could. So work that must be
  finished needs a call that the script waits for.
- **An error that ends a worker which has started ends the script**, such as that of a limit, also if another worker has started it. Catching errors or never waiting does not help. If a worker cannot start, that is only an error of `vm.create`, which the script can catch.
- **An error in a task that a worker has started in the background ends only that task** if nothing catches it, as in the script. It is reported at once, and the script has failed when it ends.
- **A call returns its arguments, and then the results**, as in Lute and the first neoc. The arguments are the same values as before, not copies.
- **Where Lute and we could differ otherwise, we do as the first neoc does**, also in the words of errors. We differ in two things: an error of a call that is
  a table arrives as one, or as its text if it cannot be copied, and a table can be inside itself or as deep as you like. The first neoc has a fixed text for these.
- **The host makes the VM of a worker**, with a function that it gives. In `neoc` that is the one that makes the first VM, so a worker may do what its script
  may do, and no more. Another host has to see to that itself.
  [Limits](2026-12-25-stop-a-script-at-its-limits.md) that this function sets hold for each VM by itself: with the same function for all, each worker has as much memory as the script.

## Consequences

- With four cores, four times the work took 1.5 times as long with a worker for each part. Starting a worker takes about 1.4 ms, and a call that does nothing 30 µs. So
  a worker is for work that takes longer than that. These numbers come from one run in a virtual machine, not from our benchmarks.
- `vm.create` holds up the script until the module is loaded, as `require` does, so that modules can use it too.
- To stop a worker or a script that never waits, another thread sets Luau's `interrupt`, which Luau allows. It raises an error wherever that is, also
  in what it left for its end, and again if it catches that.
- `print` writes each line in one piece, because Luau's own writes each value separately, and lines of two threads would mix.
- A call has room for 7,000 values, arguments and results together, because that is what fits on Luau's stack. A table is one value, however much is in it.
- Copies are not memory of a VM, so without the budget nothing would stop a script that fills the queue of a busy worker with large ones. Node.js, Deno and Bun
  have no limit. `neoc` allows 1 GiB and 256 workers. What a copy takes is counted to a few bytes for each value, not exactly.
- The second thread of a worker is there because what is local to a thread goes after its last function, and can block too, so nothing
  else knows when a worker is really gone.
- At the most workers, `vm.create` first lets Luau look for those that nothing can call any more, and waits a tenth of a second for them to end.
- Nothing can stop a function of Rust that blocks, such as one that sleeps. The thread of such a worker ends when the function returns, or with the program. A
  module that must be stopped at any time needs a process of its own, for that job.
- A question of `neoc` at the terminal ends with its run too. On Unix, neoc opens the terminal anew for it, so that a read never waits. Windows cannot end a read that has begun: there, nobody is asked again before somebody has pressed Enter.
- A cancelled call goes on in the worker if that has begun it, and its answer is dropped. If not, it never runs, and its arguments are dropped at once.
- A call whose coroutine nobody can resume any more fails, once Luau has collected that in the worker. An idle worker with open calls looks after a
  second, and then after twice as long each time, up to a minute.
- `vm.create` leaves out functions without a name, such as those in a list.
- In Lute, a worker with an error in a call ends the process, and one that waits answers with nothing. Neither was worth keeping.
- `lute/vm.test.luau` needs files, so it is still to pass.
- Open: memory that two VMs share, for large data, and a pool that picks a free worker.
