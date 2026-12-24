# Work in a dev container, and measure on a reserved core

Date: 2026-12-23

## Status

Proposed

## Context

Agents on Windows, macOS and Linux each had tools of their own, so a check could pass on one computer and fail on another, or in CI. Times came from
whatever system the agent was on, with whatever else was running there. A VM of its own
[does not keep that out](../.journal/2026-12-23-noise-of-containers-and-vms.md).

## Decision

Agents do all their work in one [dev container](../.devcontainer/), built on the image that CI uses. [Dev containers](https://containers.dev)
are an open standard, so we need no tool of our own.

Times come from the same container on our server, on a [core that nothing else uses](../bench/server/) while the measurement runs. As
[LLVM advises](https://llvm.org/docs/Benchmarking.html), the kernel moves all other work off the core, and the clock is fixed. A helper that keeps
waking the unused half of the core is our own addition: it prevents most of the
[stalls](../.journal/2026-12-23-stalls-on-a-reserved-core.md) that this processor has in many programs, not only in neoc.

## Consequences

- Once accepted, this replaces the isolates as the source of the times we report, in
  [Guard speed against pinned runtimes](2026-12-23-guard-speed-against-pinned-runtimes.md).
- What a project needs goes into the Dockerfile. What an agent installs by hand is gone with its container.
- Sign-ins are kept in a Docker volume. Any code in the container can read them, so they should reach neoc2 only.
- Benches on different cores run side by side. A second one on the same core waits.
- While a bench runs, the rest of the server has one core less, and all of it runs at 3.4 GHz instead of up to 4.4.
- Whoever starts a bench needs root on the server, so agents in a container ask their coordinator.
- The helper makes neoc 2.5% slower, whatever its version. Other runtimes can lose more, LuaJIT 10%, so comparisons with them shift a little.
- A bench has one CPU, so a runtime that works on several threads loses more than neoc does: `objects` in Go takes about 1.7 times as long against
  neoc as in the baseline of the [guard](../bench/runtimes/README.md), which had two CPUs of another processor.
- Times hold for this one processor, an i5-11400. It is also the one that CI runs on.
