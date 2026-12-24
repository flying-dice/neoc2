# 2026-12-23: stalls on a reserved core

On our server, an i5-11400, the same run of neoc sometimes took up to 6.6 times as long, on a core of its own at a fixed clock. The processor then
guesses ordinary conditions wrong for a while. The instructions are the same, and nothing else runs on the core. This is how many runs took over 1.1
times the median, with the other half of the core on:

| `fib` in | On the server | Worst | On a PC with an i7-13700K | Worst |
|---|---|---|---|---|
| Rust, no runtime | 7 of 146 | 3.67x | 1 of 500 | 1.10x |
| LuaJIT | 54 of 383 | 3.61x | 0 of 246 | 1.05x |
| Node.js | 7 of 50 | 4.08x | 13 of 132 | 1.33x |
| neoc | 113 of 1761 | 6.59x | 3 of 383 | 1.48x |
| Go | 1 of 304 | 1.11x | 0 of 278 | 1.03x |

- **It is not neoc,** and not a JIT, an interpreter, heat, the power limit, one bad core or where the code is in memory. We found no report of it.
- **Switching off the other half of the core prevents it,** at no cost: of 256 runs of neoc on cores 3 and 5, 0 were over 1.1x. Of 256 each
  in turns with these, 18 were with that half idle, 4 with it woken every 2 ms (2.5% slower), and 21 with it left to the rest of the server.
- **LuaJIT stays less steady:** 7 of 144 with the half off, but the worst 1.14x. Why the idle half matters is not known.
- **Two cores show what one hides.** In the [guard](../bench/runtimes/README.md)'s `objects`, neoc takes 6.8 times as long as Go on one core and 12.2
  times on two, where Go collects garbage beside the script. The other ratios differ by less than 6%. On two cores, 0 of 250 `fib` were over 1.1x.
