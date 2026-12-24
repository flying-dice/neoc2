# 2026-12-23: stalls on a reserved core

On our server, an i5-11400, the same run of neoc sometimes took up to 4.7 times as long, on a core of its own at a fixed clock. The processor then
guesses ordinary conditions wrong for a while. The instructions are the same, and nothing else runs on the core. Runs over 1.1 times the median:

| `fib` in | On the server | Worst | On a PC with an i7-13700K | Worst |
|---|---|---|---|---|
| Rust, no runtime | 7 of 146 | 3.67x | 1 of 500 | 1.10x |
| LuaJIT | 44 of 239 | 3.61x | 0 of 246 | 1.05x |
| Node.js | 7 of 50 | 4.08x | 13 of 132 | 1.33x |
| neoc | 95 of 1505 | 4.74x | 3 of 383 | 1.48x |
| Go | 1 of 304 | 1.11x | 0 of 278 | 1.03x |

- **It is not neoc,** and not a JIT, an interpreter, heat, the power limit, one bad core or where the code is in memory. We found no report of it.
- **Waking the other half of the core every 2 ms prevents most of it.** Of 789 runs of neoc with it, 5 were over 1.1x, the worst 1.29x.
  Of 789 without it, in the same tests, 41 were, the worst 4.74x. Waking more often, or doing work at each wake, was no better.
- **Why it helps is not known.** Letting that half sleep less deeply did not help. neoc gets 2.5% slower by it, LuaJIT 10%.
- **Luau's own JIT is no way around it,** but it is faster: `fib(32)` took 59 ms instead of 85 on the PC.
- **Two cores agree.** The guard ran on both at once: neoc's time over Lute's came out within 2.2%, and over Go's within 3.3%.
