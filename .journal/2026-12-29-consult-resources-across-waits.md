# 2026-12-29: consultants on native resources that stay open across waits

**Asked:** the six consultants: an object stays on the VM's thread, a method starts an operation and returns a ticket, and a function on another thread
waits for it. The interface does not change. What fails, and what does the interface need most later?
What we propose is in [the decision](../decisions/2026-12-29-keep-native-resources-open-across-waits.md).

**Take**
- Bun: wait in short rounds. A thread that waits [cannot be stopped](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html), and all VMs share 512.
  With rounds, a stopped script gives its thread back soon, whatever the operation does.
- All six: a script's deadline does not reach the operation, and an object may be collected late or never. So each operation has a time limit of its own.
- Go, Node.js, Bun, Python: results that nobody fetches pile up. An object has only so many operations, and a result is kept for only so long.
- Go, Node.js, Bun: the Luau function that waits must hold the object, or the collector closes it under the operation.
- Deno, Go: a cancel that comes before the wait must count, and [closing ends what is pending](https://github.com/denoland/deno_core/blob/main/core/io/resource.rs).
- Python: after a cancel, redis-py [gave one command's reply to the next](https://github.com/redis/redis-py/issues/2624). The guide warns of it.

**For later:** four want "nobody waits for this call any more" first. Node.js and Bun want a call that is started with a function to call when it is
done, and that `neoc` can cancel, so that no thread waits. They need the first as well.

**Leave:** adding either now. M4 settles how things run at the same time, and the stories here work without them.
