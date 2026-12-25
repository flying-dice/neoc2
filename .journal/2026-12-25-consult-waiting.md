# How others wait

Asked for event loops, order, errors and cancelling: Lute 1.0.0 by its sources, and what Go, Deno, Bun, Node.js and Python do.

- All but Go run tasks on one thread that nothing interrupts. Go's way needs locks in scripts, which Luau does not have.
- Lute's own `task` prints an error that nothing catches and goes on. In the others it ends the program, Python's `asyncio` aside.
- Deno lets others go on even if a result is there at once. Python's `await` of what is ready does not. A new task there waits for its turn, unless the program
  opts into starting tasks at once, which changes the order.
- Python would hide a wait from a coroutine that the script resumes itself. In Luau `lua_break` could do that. Lute, Lune and Roblox do not, and scripts
  start work in the background with `coroutine.wrap`, so we do as they do.
- Lute's `task.test.luau` passes unchanged.
- `lua_cpcall` leaves its data on the stack of the function, so what counts from 1 there was off by one, and crashed later in the garbage collector.
- A script's own `__tostring`, or what it leaves for its end, can call `setfenv(0, {})`. On the main state that takes the globals of the next script, so such
  code only runs on a new state.
- A coroutine that returned with results on its stack still counts as suspended. They have to go before anyone asks.
- A review found 12 defects. Most were one mistake: something else had resumed a coroutine that was still scheduled. Now every function that waits says what
  happens then, and one that has ended holds up nothing.
- For workers, Lute has a VM for each too, but a call that waits in one answers with nothing, and an error in one ends the process.
- Under valgrind, threads run one at a time, and a busy one starves the others for minutes. `--fair-sched=yes` lets them take turns.
- `coroutine.wrap` refuses a coroutine that has something left for its end. `coroutine.resume` runs that.
