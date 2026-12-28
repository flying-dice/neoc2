# Count the memory of Luau's own tools

Date: 2026-12-25

## Status

Proposed. Chosen by [a panel](../.debates/2026-12-25-count-the-memory-of-luaus-own-tools.md), as the owner asked for open designs. The owner has not looked at the
outcome yet.

## Context

`@lute/luau` lets a script parse, compile and check source. Luau takes memory for that outside of the VM, and a short source can need very much of it.
Without counting it, a script gets past the memory limit of its VM. Estimates from the source missed new cases in each review.

## Decision

While one of these functions runs, `operator new` counts what it gives out on that thread, as ClickHouse does for each query. The host
of the VM gets each change of the count, and can refuse. Then the function ends with Luau's usual error, `not enough memory`, and all that it took is free
again. `luau-vm` counts it for [the memory limit of the script](2026-12-25-stop-a-script-at-its-limits.md), and also refuses what is more than 1 GiB for the
scripts of a thread. A table of addresses tells which blocks were counted, so that others can be freed there too.

## Consequences

- One number limits all of these functions, without a rule for each kind of source. It is enough for an ordinary source of 16 MB.
- Luau collects no garbage while one of these functions runs. So for the memory limit, all that one call takes is like one large piece: it can be refused
  while there is still garbage.
- Scripts can compile with optimisation level 2, as in Lute.
- Parsing and compiling are as fast as before, for one line and for 20,000.
- `operator new` and `operator delete` are replaced for the whole program. While none of these functions runs, they do what the usual ones do. A host
  in C++ that replaces them itself has to choose.
- Valgrind needs `--soname-synonyms=somalloc=nouserintercepts`, or it puts its own in their place.
- Not counted: what it takes to compile the scripts and modules that run, because that happens for the host. The
  VM of a `.config.luau` that is run to check types does not count for the script either, and can take up to 64 MiB. Each
  configuration can run for 2 seconds, but there is no limit on the time for parsing, compiling and checking.
