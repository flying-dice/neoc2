# Run on one thread first

Date: 2026-12-23

## Status

Accepted

## Context

Many threads and async shaped much of the old neoc, and made its costs hard to see.

## Decision

One VM on one thread, as fast as it can be. Async and many threads come later.

## Consequences

- Rust functions offered to scripts need not be safe to share between threads.
- A slow Rust function holds up its script.
- Many threads will need a decision of their own, and may change the API.
