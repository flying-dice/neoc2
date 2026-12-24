# 2026-12-24: Luau's own optimiser

Trial, branch `trial/luau-tuned` on top of !29. neoc compiled scripts at Luau's level 1. Level 2 also inlines functions and unrolls loops. Times are from a
cloud VM, best of five rounds, against !29. Above 1x is faster.

| Programs | Geometric mean | Faster by over 5% | Slower by over 5% |
|---|---|---|---|
| our 9 benchmarks | 0.99x | 0 | 0 |
| 40 small ones of Luau's | 1.30x | 16 | 2 |
| 18 larger ones of Luau's | 1.10x | 6 | 0 |

- It helps where small functions are called in loops, such as hashing. The median is about 1x.
- It takes longer to compile: 40,000 lines went from 0.41 s to 0.52 s.
- Method calls stay as they were. Why is in [where method calls lose to Node.js](2026-12-24-where-method-calls-lose-to-nodejs.md).
- **No clear gain, within noise of 2 to 5%:** type information for native code, all of Luau's unfinished features, clang, a profile-guided build, mimalloc, and a larger
  heap before collecting.
- The compared C++ in `bench/twin.cpp` uses the same level. The instruction counts in `bench/baseline.txt` were not made again.
