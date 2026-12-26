# Create VMs as Lute does

Date: 2026-12-26

## Status

Proposed. The owner has decided that what scripts see is Rust's or Lute's and nothing of our own, and that Lute comes first. How it is built is not looked at yet.

Adds to [one thread first](2026-12-23-run-on-one-thread-first.md), which left many threads for later. Takes the place of a proposal with workers of our own (!45).

## Context

A script should be able to use more than one core. Lute has `vm.create` for that, which runs a module in a VM on another thread and copies what goes in and out. We had
built more on top of it: limits on how many there are and what they hold, an order in which they end, and whole lines from `print`. Together that was several times
as much code, and its reviews found no end.

## Decision

- **`vm.create` does what it does in Lute**, with its words for errors. Where Lute's main branch has corrected version 1.0.0, we follow that: a call returns only its
  results, an error in a call is one for its caller, and vectors and buffers are copied too.
- **A VM ends as in Lute**: when nothing can call it any more, or the run of the script ends, it is told to stop, and whoever lets go of it waits for its thread. So no thread is ever left behind,
  and nothing has to be counted.
- **A busy loop stops too.** Lute waits for it for ever. We use what already stops a script at its time limit.
- **A script with limits cannot use it.** `create` is an error in a VM that has any, so that it is no way around them. `neoc` has none.
- **The other VM has the permissions of the script**, and cannot ask for more. From the first `create` on, `neoc` asks no questions at all: another thread could print something over them.
- **`exit` ends the process at once.** What C++ does at a usual end would take away what the other threads still use. If one of them is printing something that nobody reads,
  `exit` gives up on the output after 5 seconds. Otherwise it waits until everything is read, as without other VMs.
- **One copy takes at most 1 GiB.** A few tables that are in each other many times would otherwise need more memory than there is, which ends the process.

## Consequences

- As in Lute, a script can start as many VMs as there is memory for, `create` holds up all tasks until the module is loaded, and lines that two VMs print at the same time can mix.
- A Rust function that takes long in another VM, or one of Luau's own, holds up the end of the script. `exit` does not wait for it.
- As in Lute, a call whose coroutine in the other VM is closed gets no answer. Here it is an error for the caller once Luau has collected that coroutine.
- An error of a Rust function arrives as its text, without its code, because in Lute it is a text.
- An open file belongs to the VM that opened it. Its handle can be copied, but is closed for any other.
- `u64`, `i64` and Rust values cannot be copied. They are not Lute's.
- Each VM takes about 1.3 ms to start.
- Threads of Rust's standard library are a decision of their own.
