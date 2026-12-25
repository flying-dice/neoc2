# Give each worker a VM of its own

Date: 2026-12-25

## Status

Proposed. [A panel of experts](../.debates/2026-12-25-workers.md) decided what was still open, as the owner had asked. The owner has not looked at the outcome yet.

Answers what [one thread first](2026-12-23-run-on-one-thread-first.md) left open about many threads. Builds on [coroutines that wait](2026-12-25-let-coroutines-wait-as-in-lute.md).

## Context

Heavy work should use all cores. Luau has no way to run two threads in one VM. Lute has `vm.create(path)`: it runs a module in another VM on
another thread, and gives the script its functions.

## Decision

- **Scripts get Lute's `vm.create`.** A worker is one thread with one VM, which never moves to another thread. A script picks how many it wants.
- **The two share nothing.** Arguments and results are copied: `nil`, booleans, numbers, `u64`, `i64`, texts, and tables of these without their metatables, and
  not frozen. A table that is there twice, or inside itself, arrives that way. Anything else is an error.
- **A call waits as any async function does**, and gets exactly one answer: the results, the error, or why no other answer can come: the worker cancelled it, forgot it or has ended.
- **A worker ends with the script that started it**, whatever it is doing, and that waits until it is gone. Once Luau has collected everything that could
  call it, it ends when it has nothing left to do. So work that must be finished needs a call that the script waits for.
- **An error that nothing in a worker catches ends only its task**, as in the script. It is reported at once, and the script has failed when it ends.
- **A call returns its arguments, and then the results**, as in Lute and the first neoc. The arguments are the same values as before, not copies.
- **Where Lute and we could differ otherwise, we do as the first neoc does**, also in the words of errors. We differ in two things: an error of a call that is
  a table arrives as one, or as its text if it cannot be copied, and a table can be inside itself or as deep as you like. The first neoc has a fixed text for these.
- **The host makes the VM of a worker**, with the function that makes its own. So a worker may do what its script may do, and no more.
  [Limits](2026-12-25-stop-a-script-at-its-limits.md) that this function sets hold for each VM by itself: each worker has as much memory as the script.

## Consequences

- With four cores, four times the work took 1.5 times as long with a worker for each part. Starting a worker takes about 1.4 ms, and a call that does nothing 30 µs. So
  a worker is for work that takes longer than that. These numbers come from one run in a virtual machine, not from our benchmarks.
- `vm.create` holds up the script until the module is loaded, as `require` does, so that modules can use it too.
- To stop a worker that never waits, another thread sets Luau's `interrupt`, which Luau allows. It raises an error wherever the worker is, and
  again if the script catches that. A Rust function that blocks cannot be stopped, so the script only ends after it.
- `print` writes each line in one piece, because Luau's own writes each value separately, and lines of two threads would mix.
- A call has room for 7,000 values, arguments and results together, because that is what fits on Luau's stack. A table is one value, however much is in it.
- Copies are not memory of a VM, so nothing else would stop a script that fills a busy worker's queue with large ones. The calls that wait there can have
  arguments of 1 GB together, and another one is an error. The same goes for the results of a worker that a busy script has not taken yet. Node.js, Deno
  and Bun have no limit.
- Nothing can stop a function of Rust that blocks, such as one that sleeps. A script that ends waits 5 seconds for such a worker, and then leaves its
  thread behind, which ends when the function returns, or with the program.
- A cancelled call goes on in the worker if that has begun it, and its answer is dropped. If not, it never runs, and its arguments are dropped at once.
- A call whose coroutine nobody can resume any more fails, once Luau has collected that in the worker. An idle worker with open calls looks after a
  second, and then after twice as long each time, up to a minute.
- `vm.create` leaves out functions without a name, such as those in a list.
- In Lute, a worker with an error in a call ends the process, and one that waits answers with nothing. Neither was worth keeping.
- `lute/vm.test.luau` needs files, so it is still to pass.
- Open: memory that two VMs share, for large data, and a pool that picks a free worker.
