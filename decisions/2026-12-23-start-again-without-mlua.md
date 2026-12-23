# Start again without mlua

Date: 2026-12-23

## Status

Accepted

## Context

The old neoc went through many versions, on top of mlua. Nobody could say what each part cost.

## Decision

A new repository that embeds Luau directly, without mlua. No old code is copied. Old findings are ideas to test again.

Additions are small, and each is tested for lost speed.

## Consequences

- We know, and can measure, everything between a script and Rust.
- The unsafe code is now ours. It needs an independent review whenever it changes.
- Things that mlua gave us for nothing have to earn their place again.
