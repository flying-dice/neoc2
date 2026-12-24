# Guard speed against pinned runtimes

Date: 2026-12-23

## Status

Superseded by [Compare every change with other runtimes](2026-12-24-compare-every-change-with-other-runtimes.md)

## Context

A comparison with our own last version does not show whether neoc is fast, and slow drift goes unseen.

## Decision

A few benchmarks always run, against fixed versions of Lute and Go. Lute uses the same engine, so it is the clean reference. A wider suite compares
common operations with other runtimes, such as Python, Node.js and Bun, when we want the picture.

Timings we report come from the isolates: small Linux VMs on one PC, where nothing else runs during a measurement.

## Consequences

- Lute and Go change only on purpose, and the limits are measured again when they do.
- The limits must be wider than the noise of the machine that runs them.
