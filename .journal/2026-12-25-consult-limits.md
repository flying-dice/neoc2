# 2026-12-25: how others limit scripts

**Asked:** the six consultants: we stop a script over its time or memory from a watchdog thread, with an error that it cannot catch, and keep the VM.

**Take**
- An error that comes again until the script has ended, as V8's
  [`TerminateExecution`](https://github.com/nodejs/node/blob/main/src/node_watchdog.cc). Python's is raised once, and
  [a script that swallows it runs on](https://docs.python.org/3/library/asyncio-task.html#task-cancellation).
- Bun: withdraw the deadline [before the run returns](https://github.com/oven-sh/bun/blob/main/src/jsc/bindings/vm/NodeVMRunTermination.cpp), under a
  lock, or a late one stops the next script. Go said the same.
- Go: collect more near the limit, but [never without end](https://go.dev/doc/gc-guide#Memory_limit). So a sixteenth of the limit must be used in
  between.
- Lute: raise only when Luau is not collecting, and keep the reason in Rust, since a handler of the script can replace the error.

**Leave**
- Lute: collect at any interrupt. Luau's optimiser forbids it (`CodeGen/src/OptimizeConstProp.cpp`, `INTERRUPT`), so we do it only at those of a
  collection. To set Luau's goal for the collector instead was too slow: five dropped buffers of 5 MB were too much for a limit of 16 MiB.
- Deno: let memory go over the limit while stopping. We need none of Luau's memory for that.
- Deno: a second limit for time on the processor, and Python: a call with which Rust functions ask whether to stop. Later, if someone needs them.

**All six warned** that uncounted native memory and native calls that nobody can stop remain. So the feature says it, and promises no safety against
hostile scripts.

**Found on the way:** Valgrind runs one thread at a time, and a busy script kept the watchdog out for minutes. `--fair-sched=yes` ends that.
