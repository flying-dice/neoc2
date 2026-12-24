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
The dev container has all these tools. Counting cycles and cache misses needs Linux on the computer itself, not in a virtual machine.

## Add a benchmark

Make a folder `GROUP/NAME` with a `benchmark.luau`, `.js`, `.py` or `.lua`. There is nothing to configure:

- Every program works by itself, does the same work and prints the same result. `run.sh` checks the result.
- Its first line is a comment that says what it does. The report shows it.
- neoc and Lute take `benchmark.luau`, or `benchmark.lua` if that will do for them too.
- A file such as `neoc.sh` replaces the command for that runtime, as in [native](native/).

## In CI

On every merge request, the job `benchmarks` runs them on [two cores of our server that nothing else uses](server/), also against neoc from before
the change, and puts the report in a comment. It fails if neoc takes 1.1 times as long as before, or more. "Not comparable" means that neoc from
before the change cannot run a benchmark, or gets another result.

The job `investigate` runs `trace.sh` and `profile.sh` there: start it by hand, with `BENCHMARK` and `RUNTIMES`.

The memory of the server is shared, so all times can rise together while it is busy. Compare within one report, not between two.
