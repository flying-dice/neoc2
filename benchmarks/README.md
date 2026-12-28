# Benchmarks

The same small programs for neoc and for other runtimes: Node.js as the one to compete with, Lute as our own engine without neoc, Python, and
OpenResty's LuaJIT. Bun runs the same JavaScript as Node.js when you name it. C++ is there for calls into native code, through a file `cpp.sh`.

```sh
benchmarks/setup.sh                                           # once: the runtimes of pins.txt, on x86-64 Linux
cargo build --release -p neoc-cli -p bench

benchmarks/run.sh                                             # all benchmarks on one core, then on two, with hyperfine
benchmarks/run.sh compute/string-concat neoc bun              # one, on these runtimes
benchmarks/trace.sh compute/string-concat neoc python         # which system calls: strace
benchmarks/profile.sh compute/string-concat neoc python       # where the time and memory go: perf, GNU time, heaptrack
```

Everything they find stays in `results/GROUP/NAME/`, as the tools wrote it. `results/report.md` compares all that `run.sh` measured last.
The dev container has all these tools. Cycles and cache misses need the counters of the processor, which many virtual
machines do not show.

## Check the release speed targets

On an idle performance host, run the release scenarios with their millisecond limits enabled.

```sh
NEOC_CHECK_SPEED=1 cargo test -p neoc-cli --test features
```

Ordinary tests run the same scripts and check their output and exit status. Only the performance run repeats them against a speed target.
The shutdown deadline still applies to every run because it checks that exit does not wait for a sleeping worker.

## Add a benchmark

**A benchmark does only the work it is named for.** `arithmetic` calculates and does not format its result, `string-join` joins strings and does not
make them on the way. Anything else hides what we want to see, and it can differ between runtimes for reasons of its own.

- Make the input first, small enough to need next to no time, and use it many times: 1,000 words, not 500,000.
- Print one plain result at the end, without formatting. `run.sh` checks that all runtimes print the same.
- Do two things in two benchmarks.
- Write it as people write that language, but let every runtime do the same work.
- Let neoc work for 20 to 100 ms, and Node.js for 5 ms or more. The report says "too short" when the start of a runtime hides its work.

Make a folder `GROUP/NAME` with a `benchmark.luau`, `.js`, `.py` or `.lua`. There is nothing to configure:

- Both names are lower-case letters, digits and hyphens.
- The first line of each program is a comment that says what it does. The report shows it.
- neoc and Lute take `benchmark.luau`, or `benchmark.lua` if that will do for them too.
- A file such as `neoc.sh` replaces the command for that runtime, as in [native](native/).
- The report takes off what each runtime needs to start, except in a benchmark with such a file, which may start something else.

## Not in CI

CI does not run them, because [our server is shared](../decisions/2026-12-27-take-the-benchmarks-out-of-ci.md). Run them by hand, on a computer that
does nothing else meanwhile. `BEFORE=DIR benchmarks/run.sh` also runs the `neoc` in `DIR`, from before a change.

What CI does run on these programs is a count of instructions, which other work on the computer does not change. The job `performance-on-main` counts
them 10 minutes after the last merge, together with what `cost` counts. If a program takes over 1.02 times as many as in the last run, the job fails
and comments on the merge request that was merged last. Nothing waits for it, and it [makes way](../bench/monitor.py) for merge requests. It reports a
slowdown once, and never many small ones below that limit.

Compare within one report, not between two: all times can rise together while a computer is busy.
