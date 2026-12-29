# Serve apps as OpenResty does, through Lute's `serve`

Date: 2026-12-28

## Status

Proposed. The owner has decided that NeoCloud's concurrency is like OpenResty's, that "the host owns the cores", and that scripts only get APIs of Rust and of Lute. The rest is ours.

## Context

NeoCloud's server has to run apps and give them the requests for their URLs. In [OpenResty](https://github.com/openresty/lua-nginx-module#description), each worker process has one Lua
VM for all of its requests, and each request is a coroutine.

An app needs a way to say what answers a request. NeoCloud before this one had a module of its own for that, `neocloud:http`. Lute has `serve` in `@lute/net/server`, which also opens the port.

In [Node.js's cluster module](https://nodejs.org/api/cluster.html), each worker calls the ordinary `listen`, but the primary process has the port and hands the connections out. Its documentation
warns not to rely "too heavily on in-memory data objects for things like sessions and login".

## Decision

- **An app is a Lute program that calls `serve`.** NeoCloud puts functions of its own behind that, which open no port and get their requests from the server. `@lute/net/server`
  itself is the same file as in `neoc`. So an app also runs with `neoc`, and there is no API of NeoCloud in scripts. The address that an app gives is for `neoc` only.
- **An app has one VM for each core**, and each request is a task in one of them. `main.luau` runs in each VM.
- **Each VM has a thread of its own**, also when there are several apps. In OpenResty all Lua code of a worker shares one thread. With threads, the system takes turns between the apps, so one that calculates does
  not hold up another. A waiting thread costs little beside its VM.
- **A VM takes a request when it is free**, from one queue for the app. All that are idle wake up for each request, and the first to look takes it. To wake only one would
  not do: that one may be calculating for another request by then, as our first version showed.
- **VMs are threads and not processes**, as in the NeoCloud before this one. A native module could end the whole server, so apps get none.
- **An app gets a list of modules that reach nothing outside of it**, and everything else is refused. The functions behind other modules are not even in the server.
- **The limits are those of [NeoCloud before this one](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neocloud/requirements/decisions/028-set-fixed-default-limits.md):** 64 MiB
  for a VM, 10 seconds for a request, 8 MiB for its body and for the files of an app. So are the rules for names, and the place of an app at `/apps/NAME/`.

## Consequences

- `Vm::run` goes on for as long as `serve` waits for the next request.
- A variable of an app belongs to one VM. Whoever counts in one gets as many counts as there are cores.
- A VM that goes over its memory loses all of its requests, and starts again, at most once a second.
- What waits outside of the VMs has limits of its own, for each app: 1,024 requests, 64 MiB of bodies and as much of answers that clients have not read. The versions of an
  app share the room for both. So one app does not use up the room of another, and the total grows with the number of apps, as the memory of their VMs does. It refuses
  more, because waiting for room could last forever.
- `@lute/crypto` hashes passwords as in `neoc`, with 1 GiB for each call that the limit of a VM does not count. Apps get an error from it until there is a better way.
- The client gets a 504 after 10 seconds, and the VM [stops the request](2026-12-28-stop-a-request-and-not-its-app.md), also one that calculates for ever. The others of the VM wait until then.
- An app that is removed or replaced answers the requests that it has, and then its VMs are stopped, with what they do in the background.

## Left open

- To share the memory and threads of one server between many apps: [#13](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/13).
- To change a running app: [#12](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/12).
- WebSockets, more modules for apps, and files that are not Luau.
