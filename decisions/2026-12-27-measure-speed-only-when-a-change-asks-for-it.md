# Measure speed only when a change asks for it

Date: 2026-12-27

## Status

Accepted. It supersedes [Compare every change with other runtimes](2026-12-24-compare-every-change-with-other-runtimes.md).

## Context

Every merge request waited about 9 minutes for the benchmarks, one merge request at a time. More than half of that measured other runtimes, which a
change to neoc does not make faster or slower. Few changes can slow neoc.

## Decision

The checks of speed are optional jobs that someone starts by hand:

- `cost` and `benchmarks` guard against a slower neoc, for a change that may have slowed it. `benchmarks` compares only with neoc from before the change.
- `other-runtimes` compares with Node.js, Lute, Python, OpenResty and C++, for a change that adds something new.

How they measure stays as the superseded decision and [Judge the cost of a change against C++](2026-12-23-judge-the-cost-of-a-change-against-cpp.md)
describe it.

## Consequences

- A merge request waits for its tests and its review, not for the two reserved cores.
- A change that slows neoc can get to main if neither its author nor a reviewer expects it. The next one who runs `cost` finds it, because that compares
  with a recorded baseline. `benchmarks` does not, because it compares only with the commit that the merge request starts from.
- To catch that soon after a merge, a monitor on main is planned as a change of its own. It holds nothing up.
