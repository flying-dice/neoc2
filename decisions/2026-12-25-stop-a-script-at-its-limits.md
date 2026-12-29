# Stop a script at its limits

Date: 2026-12-25

## Status

Proposed. The owner asked for a panel of experts to settle what is open, and [it did](../.debates/2026-12-25-limits.md). The owner has not looked at the outcome yet.

## Context

Nothing stops a script that never ends, or that takes all memory. A program that runs scripts of others needs that, NeoCloud first of all.

[Six consultants](../.journal/2026-12-25-consult-limits.md) told us how others do it. V8, which Node.js and Deno use, and JavaScriptCore in Bun stop
a busy script from another thread, with an error that it cannot catch. Go collects garbage harder the nearer a program is to its memory limit.

Luau has a callback, `interrupt`, that is "safe to set from an arbitrary thread" while a script runs (`lua.h`). It looks for it in loops, calls and
returns anyway, in native code too. An error from there is safe in native code: Luau stores where the script is before it calls, "in case interrupt errors". Anything else that changes the VM is
not: the optimiser relies on it that "interrupt handlers must never change state". Luau also calls it before and after each step of a collection.
There the VM may change, but an error is not possible.

We also follow the original neoc, where NeoCloud
[keeps an app within limits](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neocloud/requirements/stories/033-keep-an-app-within-limits.md):
the host sets a time for each call, waiting included, and a size for each VM, `neoc` itself has no limits, and after a failed call it collects all garbage
and goes on. Three things differ:

- Its memory error can be caught by the script, and does not name a line. [#7](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/7) asks that a
  script cannot catch it, and that the error names the place.
- It looks at the clock at every loop turn, call and return, which made a loop 16 times slower here.
- It says `time budget exceeded (100 ms)`, without a line.

## Decision

- **The program that runs the scripts sets limits**, with `Vm::limit`. There are none by default. `neoc` has no flags for them: it runs your own
  scripts, and the operating system can limit a program.
- **Time** is elapsed time, for one run with all its tasks. Time on the processor would let a script wait for ever. A script that ends by itself, but too late, has
  failed too, so a host can rely on the time of what succeeds.
- **Memory** is what Luau's allocator holds for one VM, never more than the limit while a script runs. What Luau's parser, compiler
  and type checker hold for a script that calls them counts with it, until they are done. The program itself is not limited.
  Copies of arguments for [native functions on other threads](2026-12-25-let-native-modules-only-describe-themselves.md) count too, until
  the function returns, and Luau gets that much less. If they do not fit after collecting all garbage, that call is an error, which the script can catch: it can wait for some of its calls and go on.
- **One thread for the whole process** watches the time. It sets `interrupt` when a deadline has passed, and never after the run has ended.
  So a script can go on for as long as the operating system takes to wake that thread. A callback that is
  always set, and only looks at a flag, would make a loop take 2.4 times as long, if it makes nothing.
- **Luau reads `interrupt` atomically.** For C++ its ordinary read would be a data race, whatever `lua.h` allows. Luau
  [does not want to change it](https://github.com/luau-lang/luau/issues/3057), so our build gives the field an atomic type in a copy of `lua.h`. The build stops if that line of
  Luau has changed.
- **No function starts in a stopped script.** Luau asks `interrupt` before a call that a script makes, but not when its C code or a metamethod starts
  a function, such as an error handler. Our build adds that question where these start a C function or a Luau function, in copies of `lvmexecute.cpp`
  and `lvmutils.cpp`, and stops if one of these places has changed. A script's ordinary call, `LOP_CALL`, is not touched. What already runs goes on to
  its next loop turn, call or return. Luau's compiler turns some calls of its own library, such as `rawset`, into instructions that are no call, and a
  running function can still do these until then. To ask there as well would slow down what is optimised, in the interpreter and in native code, and
  [none of the six consultants](../.journal/2026-12-29-consult-stopping-callbacks.md) would do it.
- **We collect garbage before the limit is reached.** It counts until then. When half of what was free is used up, we have Luau call
  `interrupt` at its next step of a collection, and collect everything there. We also collect before a script, if more than a sixteenth of the limit is in use.
  Luau goes on to collect by itself too. Between two of our own collections, a script must use at least a sixteenth of the limit, so that a script
  near its limit does not only collect.
- **Over a limit, the script ends.** Each turn of a loop, call and return raises again, so catching it does not help. The script gets no time to
  clean up, and no warning before. The error names the limit, its value and the line. If no line runs, because the script has already ended or
  not begun yet, there is none to name.
- **A host can stop a script itself**, from any thread, with `Vm::stop_handle`. A server needs that for an app that it replaces or removes, and that never ends by itself. It works as when the time is
  up, and also wakes a script that waits. The VM runs nothing after that, so a script that is about to begin cannot escape.
- **The VM goes on after a limit.** After a script was stopped, we forget its modules and collect all garbage, so what it held is
  released. Then the next script can run.

## Consequences

- Loops and calls of a script without limits run the same instructions as before. Every VM counts its memory, which makes starting one 0.35% slower.
- A limited script is as fast in loops, with one exception. When a collection is due, `interrupt` stays set until the script makes something, and
  a loop that makes nothing took 2.4 times as long meanwhile.
- Limiting the time adds about 10 µs to a run, on a cloud machine. With a memory limit, collecting costs more
  the fuller the VM is: a script that kept three quarters of its limit in small tables, and replaced them all the time, took three to five times as long.
- Of a limit of 64 MiB, a script that keeps replacing small tables can use about 48 MiB, and with texts of 1 KB about 55. Beyond that, garbage can
  stop it. So can a single piece that is larger than half of what is free. With less than an eighth of the limit free, smaller pieces can too, and with
  less than a sixteenth any piece.
- Stopping a script in native code is safe as far as we have tested, on x86-64: a test stops one at many places, and Valgrind finds nothing wrong. To
  *pause* a script there is another matter, which we have not tested. It belongs to
  [#5](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/5).
- The time to compile counts, but nothing stops the compiler: a script that takes too long to compile fails as it starts. The same goes for a
  Rust function until it returns, and for a `.config.luau`, which has up to 2 seconds of its own.
- The memory limit counts only what these hold: Luau's allocator, the parser, compiler and type checker for a script, and those copies. [The feature](../requirements/features/018-keep-a-script-within-limits.feature) lists
  what that leaves out.
- One of Luau's own functions runs to its end too. To find a text of 0.5 MB in one of 1 MB took 5 seconds, since `string.find` without patterns
  compares again at each place and never looks at `interrupt`. To close that gap needs a change in Luau, or a `string.find` of our own.
- Against hostile scripts, a program needs a process around them.

## Left open

- How much a script may print has no limit.
- How many files, connections and tasks a script may have open has none either. [Permissions](2026-12-25-refuse-what-a-script-was-not-allowed.md)
  say what it may reach, not how much. Each kind can get a limit with the module that opens it.
- What an app gets by default, and how many VMs: with NeoCloud. The original has 10 seconds for a call, 64 MiB for a VM and 2 VMs for an app on a node
  ([its decision 028](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neocloud/requirements/decisions/028-set-fixed-default-limits.md)).
- A kind of error that a program can read, instead of the text: when a program needs to tell the limits apart. Until then, none should rely on the
  words.
- Flags for limits on the command line: when somebody asks for them.
- A way for a Rust function to see the deadline, or to count its own memory: when one needs it.
