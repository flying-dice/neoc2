# Take the benchmarks out of CI

Date: 2026-12-27

## Status

Accepted. It supersedes [Compare every change with other runtimes](2026-12-24-compare-every-change-with-other-runtimes.md).

## Context

The benchmarks had two cores of our server for themselves. The server also runs other CI jobs, reviews and containers, which need those cores, and
sharing them would make the times too noisy to judge a change by.

## Decision

CI does not run the benchmarks, and the server keeps no cores for them. The [programs and scripts](../benchmarks/) stay, to run by hand. They can go
back into CI once they have a computer of their own.

## Consequences

- A merge request no longer shows or checks times. The job `cost` still counts instructions.
- The server has all its cores for everything else.
- Merge requests need no token for a comment with the report.
