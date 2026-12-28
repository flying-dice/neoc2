# `@lute/task` and `@lute/vm` in neoc, compared with the real Lute by running both

2026-12-26, evening. neoc is !69 (debug build), which works inside as Lute's `task` does. Lute is the published 1.0.0 for Linux.
93 cases for `task`, 82 for `vm.create`, 9 more. They are in `*.cases`, and `compare.py` runs them and shows what differs. The scripts in `odd-cases/` mix up turns, end coroutines early, and look at the exit status.

    python3 compare.py LUTE NEOC task.cases vm.cases more.cases        (-v also shows what is the same)

The rule, from the owner on 26 December: compatibility with Lute goes before everything else. Lute 1.0.0 is the reference, except where Lute's main has corrected it.

134 of the 184 cases give the same. This is why the other 50 do not.

## 1. Lute reads what is below the stack of a coroutine (13 cases of `task`, with those of 2)

- `task.delay` returns what is below its stack, which is `task.delay` itself or a number. neoc returns the coroutine, as Lute's type definitions say. So cancelling one works, also with `@std/task`.
- `defer` and `delay` of the running coroutine with values.

## 2. Lute hangs

- A time below 0 or NaN never ends. In neoc it is no time.
- An error in a call of another VM: the caller waits for ever. Lute's main has corrected that, and neoc does as main.
- Waiting in another VM, or creating a VM in one.
- What a module of another VM starts as it loads stands still until the first call.

## 3. Lute crashes

- A function as a result of a call, a table that contains itself, one 150 deep, 300 arguments.

## 4. Lute's main has corrected it, and neoc does as main

- A call returns only its results. 1.0.0 puts the arguments before them, which is why many cases of `vm.create` differ in their output.
- Vectors and buffers are copied.

## 5. Something else

- `task.wait` in `__iter`: our Luau is newer.
- `process.env` is not there yet: #21.
- A module can wait while it loads only in Lute's main. That is new there and not a correction, so neoc refuses it as 1.0.0 does.
