# How does the memory of Luau's parser, compiler and type checker count for a script?

Date: 2026-12-25. For [the decision](../decisions/2026-12-25-count-the-memory-of-luaus-own-tools.md).

Jonathan asked for a panel that weighs what established projects do, and for a log of it. One Claude session argued all roles below in turn. No
outside person took part.

## The question

`@lute/luau` lets a script parse, compile and check source. Luau does that in C++, with memory from `operator new`, which a VM with
[a memory limit](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/7) does not see. Lute has no such limit, so it settles nothing here. Nor does the
original neoc: its limit is for the VM too.

## The options

| | Pattern | Who does it |
|---|---|---|
| A | leave it out, and say so | Node.js: the limits of a worker affect ["only the JS engine, and no external data"][node] |
| B | estimate from the source, and set that much aside in the VM | V8 lets its host [report memory outside of it][v8], as a number |
| C | count each allocation, in a replaced `operator new` | ClickHouse, [for each query][clickhouse]. Redis counts [in its own `malloc`][redis] |
| D | give the library an allocator | [LPeg][lpeg] takes its memory from Lua's, PostgreSQL from [contexts][postgres] |
| E | do it in another process, under a limit of the system | any program |

## The debate

**The runtime engineer, for A.** It costs nothing, and against hostile scripts a program needs a process around them anyway.
*Against:* 400 bytes of source, with functions that Luau puts into each other, became 1.4 MB of bytecode, and each level more makes it six times as much.
A limit that such a script passes is no limit. Node.js at least says so, but its scripts do not get the compiler as a function that is meant to be used.

**The minimalist, for B.** A few lines, no global effect. It was our first version.
*Against:* it failed three times in review. After 128 bytes for each byte of source came joined constant texts, then functions put into each other, then the
checker, which copies a table for every call. Each needed a rule of its own, and scripts lost optimisation level 2, which Lute has. An
estimate that is safe for the worst source refuses ordinary ones.

**The database engineer, for C.** One place, exact, and nothing to update with Luau. ClickHouse has the same problem, queries of many users in one
process, and solves it this way, also with an exception where the memory ends.
*Against, by the maintainer:* it replaces `operator new` for the whole program, also for hosts that link this crate with C++ of their own. Two libraries that
both replace it do not go together.
*Answer:* while no script parses, compiles or checks, it only does what the usual one does. A host that has its own gets an error of the linker or
an uncounted parser, not wrong memory: both end in `malloc`.

**The C++ library author, for D.** The cleanest, where a library offers it.
*Against:* Luau's does not. Its tree has an allocator of its own, but the compiler and the checker use the containers of `std` everywhere. That is
a fork of Luau.

**The security engineer, for E.** The only one that also bounds time and stops at bugs in Luau.
*Against:* starting a process for each `parse` takes about a millisecond and more, where parsing a line takes 24 µs. Lute's tests and tools parse many small
sources. A host can still do this for all of a script.

## Where it ended

C. The runtime engineer and the security engineer agree, because it does not stand in the way of a process around it. The maintainer agrees on two
conditions: nothing changes outside of these functions, and Valgrind still checks them. The objection that stays is a host with an `operator new` of its own.

[node]: https://github.com/nodejs/node/blob/main/doc/api/worker_threads.md
[v8]: https://github.com/v8/v8/blob/main/include/v8-external-memory-accounter.h
[clickhouse]: https://github.com/ClickHouse/ClickHouse/blob/master/src/Common/new_delete.cpp
[redis]: https://github.com/redis/redis/blob/unstable/src/zmalloc.c
[lpeg]: https://github.com/roberto-ieru/LPeg/blob/master/lptree.c
[postgres]: https://github.com/postgres/postgres/blob/master/src/backend/utils/mmgr/README
