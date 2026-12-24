# Work in a dev container, and measure on reserved cores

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

Times come from our server, in a container from the same Dockerfile, on [cores that nothing else uses](../bench/server/) while the measurement runs.
As [LLVM advises](https://llvm.org/docs/Benchmarking.html), the kernel moves all other work off these cores, the clock is fixed, and the other half of
each core is switched off, so that it runs one thread instead of two. Without that last step this processor
[stalls](../.journal/2026-12-23-stalls-on-a-reserved-core.md) in many programs, not only in neoc.

By default, every bench runs on one core and then on two, so that trouble which only several threads have shows up too. Each of the two starts from
the same freshly built state.

## Consequences

- Once accepted, this replaces the isolates as the source of the times we report, in
  [Guard speed against pinned runtimes](2026-12-23-guard-speed-against-pinned-runtimes.md).
- What a project needs goes into the Dockerfile. What an agent installs by hand is gone with its container.
- Sign-ins are kept in a Docker volume. Any code in the container can read them, so they should reach neoc2 only.
- Two benches can run side by side, one on the cores 2-3 and one on 4-5. Another on the same pair waits.
- Each bench takes two of the server's six cores from its other work, and while one runs, the whole server runs at 3.4 GHz instead of up to 4.4.
- Whoever starts a bench needs root on the server, so agents in a container ask their coordinator, who starts it from a checkout of `main`. The code
  that is measured runs only in the container.
- A runtime that works on several threads, such as Go with its garbage collector, does worse against neoc on one core than on two. So a time counts
  only with the number of cores it was measured on.
- Times hold for this one processor, an i5-11400. It is also the one that CI runs on.
