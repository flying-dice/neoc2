# Compare every change with other runtimes

Date: 2026-12-24

## Status

Superseded by [Measure speed only when a change asks for it](2026-12-27-measure-speed-only-when-a-change-asks-for-it.md). It superseded [Guard speed against pinned runtimes](2026-12-23-guard-speed-against-pinned-runtimes.md).

## Context

We want to see at a glance where neoc is much slower than others, or needs more, for the same work. The guard only said whether neoc had become
slower against Lute and Go, and it ran beside everything else on the server. Virtual machines
[do not keep that out](../.journal/2026-12-23-noise-of-containers-and-vms.md).

## Decision

CI runs the same [small programs](../benchmarks/) on neoc, on neoc from before the change, on Node.js, Lute, Python and OpenResty, and puts the report
on the merge request, in a comment. It fails if neoc takes 1.1 times as long as before, or more, in the median and in the fastest run. Each program
does only the work it is named for, and the report takes off what a runtime needs to start.

We time and investigate with common Linux tools that know nothing about neoc: hyperfine, perf, strace, GNU time and heaptrack. We write no profiler
of our own.

Two cores of our server are only for this. As [LLVM advises](https://llvm.org/docs/Benchmarking.html), nothing else runs on them, their clock is
fixed, and each runs one thread instead of two, because this processor [stalls](../.journal/2026-12-23-stalls-on-a-reserved-core.md) otherwise.

## Consequences

- The rest of the server has four cores left. One merge request is measured at a time, and the others wait.
- Every benchmark runs on one core and then on two, so that trouble which only several threads have shows up too.
- A change that slows neoc by less than the limit of 1.1 times passes. The report shows it, and how far neoc is from the others by now.
- The code of a merge request can read the token that writes the comment, because it also decides what CI does. Whoever has the token can do in this
  project what a reporter may do: read everything, comment, and write and change issues. They can also renew it. Our own copy then stops working and
  the comments fail, which gives it away, but only revoking the token ends it for sure. We accept that for a table that shows everything at a glance.
  GitLab's own [metrics reports](https://docs.gitlab.com/ci/testing/metrics_reports/) need a paid edition, and its [test
  reports](https://docs.gitlab.com/ci/testing/unit_test_reports/) need no token but would only show what became slower.
- Only times from the same report can be compared: the memory of the server is still shared.
