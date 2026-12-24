# 2026-12-24: tuning LuaJIT, and OpenResty itself

Second part of [the trial](2026-12-24-trial-of-openresty-luajit.md), branch `trial/luajit-tuned`. Six ways ran the same 52 programs side by side, best of
five rounds, on a cloud VM: neoc on Luau (!29) and on LuaJIT, and OpenResty 1.31.9.1's real nginx, which ran each program in one request. Each as it was,
and tuned. Fifteen more programs run on Luau and not on all others, 14 of them for want of `buffer`, `vector` and the like.

How many times as long tuned Luau takes (geometric mean; above 1x, the other is faster):

| | 9 of ours | 28 small | 15 larger | larger ones where Luau wins by over 5% |
|---|---|---|---|---|
| LuaJIT in neoc, tuned | 3.0x | 1.7x | 1.2x | 8 |
| OpenResty, tuned | 2.9x | 1.6x | 1.2x | 7 |
| OpenResty as it is | 2.5x | 1.5x | 1.1x | 8 |

The mean of the larger ones comes from three programs: git 8x, richards 4x, basic 2x. In the median, Luau is ahead by 4 to 14%.

Tuning gained 1.08x for LuaJIT in neoc and 1.11x for OpenResty. Both have the same changes:

- **Sorting with a comparison in Lua,** which LuaJIT compiles: 3.5x.
- **`bit32` through an unsigned integer in memory, and larger loops unrolled:** sha256 2.6x, git 1.7x. Two other ways to write it made these 4 to 17 times slower.
  LuaJIT's speed hangs on such details, and nothing warns.
- **The heap may grow to three times what is in use.** It helps larger programs and slows string-concat, with up to a fifth more memory.

Only in neoc: plain Lua is not converted, so 1,000 lines take 3.6 ms instead of 19. A script with types still takes 18. A new VM takes 0.20 ms, on Luau 0.05.

I chose the settings with the programs that then measured them, so expect a bit less elsewhere. Luau's setting is just its level 2.

Tests are as in the first part: 57 of 64 scenarios, 23 of 26 tests. Calls to Rust are not faster: 15 to 22 ns for two numbers, on Luau 13.
OpenResty's own `coroutine.wrap` made the program sieve 8 times slower than in plain LuaJIT.
