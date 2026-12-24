# Trial: neoc on OpenResty's LuaJIT

Asked by the owner, because OpenResty was faster in our comparison. Branch `trial/luajit`, not for `main`. Build it with
`cargo build --release -p neoc-cli --features luajit`. Linux on x86-64 only; nothing else was tried.

`luajit-sys` offers the functions of `luau-sys` on LuaJIT (v2.1-20261117), so `luau-vm` is nearly unchanged. darklua turns Luau's syntax into Lua, and
`prelude.lua` adds some of Luau's library.

## Speed, against Luau with native code (!29)

Times from a cloud VM, not from CI, so only the rough picture counts. Above 1x, LuaJIT is faster.

| | |
|---|---|
| Our nine benchmarks | 2.4x in the geometric mean, from 0.7x (sort, string-concat) to 35x (method-calls) |
| 29 small programs of Luau's own benchmarks | 1.9x in the geometric mean, slower in 3 |
| 15 larger ones (vibemark67, zefbench, chess) | 1.1x in the geometric mean, 0.9x in the median, slower in 9 |

Best of three rounds for Luau's programs, 44 of the 58 that ran on Luau. The other 14 need what the trial lacks, mostly `buffer` and `vector`.
Small loops suit a tracing compiler, and method-calls is almost nothing else. Four of the slow ones ran no faster on bare LuaJIT, so the
conversion does not explain them; chess did.

| Calling Rust, ns | LuaJIT | Luau |
|---|---|---|
| two numbers, as neoc offers functions today | 15 | 13 |
| `u64` to `u64` | 105 to 112 | 11 |
| two numbers through LuaJIT's `ffi`, types checked and panic caught | 3 | |

So the quick calls in the comparison need all bindings written anew for `ffi`, and `ffi` kept away from scripts: it can touch any memory.

A new VM takes 135 µs instead of 44. 1,000 lines of Luau take 20 ms from start to end instead of 13, and 40,000 take 0.73 s and 680 MB instead of
0.36 s and 57 MB. That is the conversion: LuaJIT alone reads the 40,000 lines in 24 ms.

## What works and what does not

57 of 64 scenarios pass (Luau: all), and 23 of the 26 tests of `luau-vm`, run with a larger stack because darklua's debug build needs it.

- **Works:** errors and panics through Rust, destructors, running out of memory, lines in errors, exact `u64` and `i64` calculations.
- **Read-only tables do not exist.** A script can change `math.abs` for all later scripts in the VM. A VM for each script would get around that.
- **Integers as keys:** two equal `u64` are two keys of a table. Each is an object in memory, hence the slow calls.
- **Numbers print differently, in silence:** `0.1 + 0.2` is `0.3`, not `0.30000000000000004`, and `2^53` is `9.007199254741e+15`. One of Luau's
  programs got a wrong checksum; we did not look for the cause.
- **Source nested very deeply ends the process**, in darklua. Without it, LuaJIT gives an error.
- **Endless loops:** as OpenResty builds it, LuaJIT never stopped `while true do end`. With `LUAJIT_ENABLE_CHECKHOOK` it stopped within 0.1 ms, and
  our benchmarks took about as long. The branch does not set it.
- **Missing library:** `buffer`, `vector`, `utf8`, `math.noise`, `string.pack`, frozen tables, `%*`.
- **Lute's library:** of the 137 Luau files in Lute's `lute` and `batteries` folders today, 118 convert to something LuaJIT can load. darklua cannot
  read the other 19. We ran none of them, and 97 use `buffer` or `table.freeze`. `feat/lute` also uses Luau's own `require` library, which would
  have to be replaced.
