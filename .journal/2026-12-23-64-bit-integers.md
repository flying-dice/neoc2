# 2026-12-23: 64-bit integers

- **Cost of a call** that takes and returns one, by instructions: `f64` 232, `u64` 242, C++ 242. By time a `u64` is 4% faster than an `f64`, not 16% slower
  as the prototype was. The part that takes a number for a `u64` is a function of its own: inlined, it added 8 instructions to every call.
- **Making the types** takes 14,400 instructions, 4.9% of starting a VM. The limit is 0.5%, so the first `offer` of a function that returns one makes them.
  `bench/check.sh` does not count that.
- **`next_u64(n) + 1`** takes 600 instructions more than `next_u64(n)`. More than half is Luau's, finding and calling a metamethod.
- **Table keys.** Luau places a light userdata by its lower 32 bits. 100,000 multiples of 2^32 took 18 s; ids that begin with a time look like that. The
  value now holds `bits ^ (bits >> 32)`, for 2 instructions each way: 0.04 s. Someone who picks the ids on purpose can still make them collide.
- **`u64::MAX as f64` is 2^64**, and casting that back gives `u64::MAX`. So the check used for smaller types, there and back, would take 2^64 for a `u64`.
  Everything goes through `i128` instead.
- Luau makes `<=` from `<`, and raises for `<` between a `u64` and a number before any metamethod is asked. `==` asks none.
- `lua_tolightuserdatatagged` returns null both for another tag and for 0. Ask for the tag.
- A script gets the metamethods with `getmetatable`, so each checks what it is given.
