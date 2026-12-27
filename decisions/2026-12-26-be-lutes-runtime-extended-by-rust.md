# Be Lute's runtime, extended by Rust

Date: 2026-12-26

## Status

Proposed. The direction is the owner's, in their words below. What we add to it is marked, and not looked at yet.

[VMs as in Lute](2026-12-26-create-vms-as-lute-does.md) is the first part of it.

## Context

Scripts could wait and use many cores in two ways: as in Lute, or with the threads of Rust's standard library, which bindgen refuses today. We had tried to serve both with a
mechanism of our own, and that found no end.

The owner, on what scripts see:

> We have 2 references rust APIs and lute APIs whatever we do must be one of thise

On how much of each:

> The target is that the bindgen APIs for rust must work including thread spawn etc in full. Aside from that we need to have 100% coverage of lute APIs.

On the order, later on the same day:

> Let's just focus on lute compat and working like that we will tackle the rust std threads later

On whether `neoc` is then Lute's runtime with bindgen:

> Yes but bindgen needs to support all that I agree we can be lute compatible runtime with bindgen but it seems like rust threading is going to need dedicated core work

## Decision

The owner's:

- **`neoc` is a runtime that is compatible with Lute, with bindgen.** What scripts see is Lute's or Rust's, and nothing of our own. All of Lute's functions are the goal.
- **Bindgen supporting all of Rust stays a goal**, threads included.
- **Rust's threads come after Lute**, as work of their own in the core.

Ours, which follows from that:

- Lute's library is the standard library of scripts. Its tasks are how they wait, and its `vm.create` is how they use more cores.
- Rust, through bindgen, is how scripts get what Lute does not have.
- Where Lute and Rust offer the same, each keeps its own behaviour under its own name. Neither is changed to match the other.

## Consequences

- Bindgen refuses `std::thread::spawn` until that work is done, because it takes a closure.
- How Rust's threads run Luau functions and share data is open. That will be a decision of its own, after Lute. For 0.0.1, [a script stays on one thread](2026-12-26-keep-a-script-on-one-thread.md).
