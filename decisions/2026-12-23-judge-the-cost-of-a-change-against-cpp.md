# Judge the cost of a change against C++

Date: 2026-12-23

## Status

Proposed

## Context

Time is too noisy to show a small loss. Instructions repeat, even on a busy machine. A C++ program that uses Luau's own API shows what is possible.

As first written, the rule was: no more instructions than C++, and no change adds more than 0.5%. The first core missed it. Adding two numbers takes 2
instructions more than in C++, because of how the compiler writes the sum. The time is the same within noise.

## Decision

A check counts instructions for the same work in Rust and in C++. It fails when:

- a change adds more than 1 instruction to a call
- starting a VM takes 0.5% more than before
- one kind of call, or starting a VM, takes over 1% more in Rust than in C++. Adding two numbers takes 0.7% more, so it passes.

Timings confirm.

## Consequences

- A small loss is seen in the change that causes it.
- The baseline belongs to one compiler version, and is made again when that changes.
- An equal count does not promise equal time.
