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

## In CI

Three jobs of a merge request's pipeline run on [two cores of our server that nothing else uses](server/). None starts by itself, and the merge
request does not wait for them. [AGENTS.md](../AGENTS.md) says when to start which. The first two put their
report in a comment.

- **`benchmarks`** compares neoc with neoc from before the change. It fails if neoc takes 1.1 times as long as before, or more, in the median and in
  the fastest run. The merge request then lists each of these benchmarks under Code Quality. "Not comparable" means that neoc from before the change
  cannot run a benchmark, or gets another result.
- **`other-runtimes`** compares neoc with the other runtimes.
- **`investigate`** finds out why neoc became slower, once `benchmarks` has run: it runs `trace.sh` and `profile.sh` on what became slower, with neoc
  from after and from before the change. The merge request links to what they find, as "Why neoc became slower". For any other benchmark, start it with
  the variables `BENCHMARK` and `RUNTIMES`.

The comment takes a token, which is valid for a year. The owner makes it in a clone of this repository:

```sh
glab token create "Bench report" --access-level reporter --scope api --duration 52w | glab variable set BENCH_COMMENT_TOKEN --masked --hidden
```

And renews it there before it runs out, which ends the old token at once and keeps the author of the comments:

```sh
glab token rotate "Bench report" --duration 52w | glab variable update BENCH_COMMENT_TOKEN --masked
```

Once it has run out, delete the variable in GitLab and make a new one. That is another author, who cannot change the old comments, so delete those on
open merge requests.

The memory of the server is shared, so all times can rise together while it is busy. Compare within one report, not between two.
