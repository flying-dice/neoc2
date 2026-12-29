# Stop a request, and not its app

Date: 2026-12-28

## Status

Proposed. It follows what NeoCloud does today, and [the host owns the cores](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/wikis/roadmap#the-model-1), the owner's model for its
successor.

## Context

A server keeps an app's script running, and each request is a task in it. The [time limit](2026-12-25-stop-a-script-at-its-limits.md) that we have is for the whole script: one slow request would end all
others, and an app could not run for longer than one request may take.

[NeoCloud today](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neocloud/requirements/stories/033-keep-an-app-within-limits.md) gives each request
a deadline of its own, waiting included. The others go on when one is stopped. The memory is limited for the VM, which all its requests share.

## Decision

- **`Limits::request` is the time for each request**, waiting included, from when the host has got it until its function has returned. So the time that it has waited for a VM counts, and the host says how much
  that is. Requests start in the order they came: none ends before one that has started earlier.
- **A Luau file of the host says what a request is**, with `spawn(f, on_stopped, waited)` of `request_functions`. Lute's server uses it for each call of a handler, so an
  app needs nothing new. Without a limit it is Lute's `task.spawn`.
- **A coroutine belongs to the request of the one that made it**, as Luau tells us with its callback `userthread`. We do not go by who resumes it: requests wake each other when they wait for
  the same thing, and must not pay for each other then.
- **A late request is stopped as a late script is:** each loop turn, call and return raises again. That ends with the coroutines of the request. Once none runs, the rest is
  dropped: its turns, timers and calls. Its coroutines are closed, so that no other request can wake them.
  Then they hold nothing any more, also if the script keeps them. What the script has put elsewhere itself stays.
  Those that wait when its time is up fail at that moment, so nothing can resume them or run what they have left for their end. Luau's `interrupt` only marks them, which is safe in native code, and the loop closes them later.
- **`on_stopped` gets the reason in a turn of its own**, outside the request, so that the server can answer it. What the request itself does then would be stopped too.
- **Work outside a request may wait for ever, but not be busy for longer than the same time without a wait.** This is what an app does while it loads, and what a finished request has left running. Otherwise an
  endless loop there would never end.
- **What a request calls of others does not end with it.** A generator that all requests use is background work. While a request runs it, its own time only begins when that of the request is up. So a late request does not break
  what others need, and an endless loop in there still ends.
- **What resumes a request does not end with it either,** such as a worker that hands out turns. Its time stands still while the request runs. Luau tells when a coroutine is resumed and when it stops running, with its
  callbacks `preresume` and `postresume`, which are only set with this limit. They also tell at once when a request is over, whoever has resumed it.
- **The memory limit stays that of the VM.** Luau does not tell which request holds a table that several can reach.
- **One alarm for each VM.** It is set for the first deadline. When it rings, Luau's `interrupt` looks at the clock, and sets it for the next one. While something is late, each loop turn, call and return
  asks whether that is what runs. So a request that is in time costs no message to the watchdog,
  and a VM whose requests are all quick wakes it once in the time that a request may take.

## Consequences

- While one request is busy, the others of its VM wait, and their time goes on. Some can be late for that reason. NeoCloud today lets others have a turn meanwhile; that needs a pause in native code, which we have not tested.
- **What a stopped request holds is released before the next turn of its VM**, on the thread of that VM, because nothing else may touch its coroutines. A busy request first has to come to a loop turn, call or
  return. If another request is busy when the time is up, that one's turn ends first. Then the loop drops the turns, timers and calls of the late one and closes its coroutines, and only then `on_stopped` gets
  its turn. Luau frees the memory itself at a later collection.
- **What the app has put elsewhere stays with the app:** globals, tables and variables outside of the request, what functions that it keeps refer to, and background work.
- A request whose time is up before it starts never begins. Only its `on_stopped` is called.
- A stopped request gets no time to clean up. What it has half changed in the tables of its app stays that way, and a lock written in Luau stays taken.
- What a request makes for others, such as a worker that it starts for all, is closed with it if it is stopped. An app should start such things while it loads.
- A request keeps a list of its coroutines, so making, resuming and freeing one takes a little longer in a VM with this limit.
- As with the other limits, a Rust function and Luau's own, such as `string.find`, run to their end first. Other VMs are only safe from that on a thread of their own.
- Requests are not counted, so a server has to limit how many it lets in.
