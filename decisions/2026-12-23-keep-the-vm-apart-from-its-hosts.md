# Keep the VM apart from its hosts

Date: 2026-12-23

## Status

Accepted

## Context

neoc was one crate with the VM and the command line. NeoCloud's host will need the VM without the command line.

## Decision

`luau-vm` is a library that runs scripts and knows nothing of files or arguments. Each program that hosts it is a crate of its
own: `neoc-cli` first, NeoCloud's host later.
Deno splits its engine, [`deno_core`](https://github.com/denoland/deno/tree/main/libs/core), from
[its command line](https://github.com/denoland/deno/tree/main/cli) in the same way.

## Consequences

- What every host needs goes into `luau-vm`. What only one needs stays out.
- A host must give the VM enough stack (see `Vm::run`).
