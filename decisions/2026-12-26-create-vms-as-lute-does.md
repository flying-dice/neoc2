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

- **`vm.create` does what it does in Lute**, with its words for errors. Lute 1.0.0 is [the reference](2026-12-25-let-coroutines-wait-as-in-lute.md). Where Lute's main branch has corrected that, we follow it: a call returns only its
  results, an error in a call is one for its caller, and vectors and buffers are copied too. A `nil` at the end of arguments or results is lost, as in both.
- **We stop where Lute crashes or hangs.** There, a function as a result, a table that contains itself, one that is very deep, or 300 arguments end the process. Here each is an error, or works. There, waiting in another VM or creating one from it,
  and what a module starts as it loads, stand still until the next call or for ever. Here they go on. If the coroutine of a call is closed in the other VM, the caller waits for ever there. Here it gets an error at once. If nothing refers to that coroutine any more, it gets the error once Luau has collected it.
- **A VM ends as in Lute**: once nothing can call it any more, or the run of the script has ended, it takes no more calls, and goes on until nothing that it has started is left to do.
  If its module does not load, what that has started does not go on.
  A loop without an end then keeps the program running. Closing a VM returns the threads that are still
  ending, and whoever has them waits after letting go of everything else: `neoc` for those of the script, and for those of another VM the small thread that outlives it. So none is ever left behind,
  and nothing has to be counted. We had stopped them first, but then a script that hands over some work and ends would lose it without a word.
- **Luau's collector does not wait for a VM**, unlike in Lute. The VM could be waiting for another that is collected next, such as for the end of a pipe, and then the collection would never end.
- **A script with limits cannot use it.** `create` is an error in a VM that has any, so that it is no way around them. `neoc` has none.
- **The other VM has the permissions of the script**, and cannot ask for more. From the first `create` on, `neoc` asks no questions at all: another thread could print something over them.
- **`exit` waits for the output, as in Lute**, which [calls C's `exit`](https://github.com/luau-lang/lute/blob/a4fbce2b78fe307878c2dfe594e753c33a574836/lute/process/src/process.cpp#L492-L498). If nobody reads what a VM is printing, that takes until somebody does. We looked at
  giving up after some time, which loses output of a script whose reader is slow. After the output, the process ends at once: what C++ does at a usual end would take away what the
  other threads still use.
- **Modules load from where `neoc` has started**, in every VM. The current directory belongs to the whole process, and any VM can change it. So `neoc` always asks by full paths. Where the system
  does not take one, such as a very long one, it goes from the directory in which it has started, which it keeps open. On Windows, Rust's library makes the system take long paths.
- **Copies are Lute's, with one bound.** [Lute](https://github.com/luau-lang/lute/blob/a4fbce2b78fe307878c2dfe594e753c33a574836/lute/vm/src/spawn.cpp#L23-L70) copies each value each time that it occurs, however much that is. So do we, up to 1 GiB for one copy, because Rust ends the
  process when there is no more memory. A table that occurs many times is looked through only once, or a few huge empty ones could keep a VM busy for hours. A copy also stops when its caller or its VM does.

## Consequences

- As in Lute, a script can start as many VMs as there is memory for, `create` holds up all tasks until the module is loaded, and lines that two VMs print at the same time can mix.
- `exit` does not wait for the other VMs. It is how a script ends although one goes on.
- An error that nothing in another VM catches is told, and changes nothing about the status of the script.
- As in Lute, a call runs also if its caller was closed, and the script waits for it. An error of that call is still told, but its values go nowhere.
- An error of a Rust function arrives as its text, without its code, because in Lute it is a text.
- An open file belongs to the VM that opened it. Its handle can be copied, but is closed for any other.
- `u64`, `i64` and Rust values cannot be copied. They are not Lute's.
- Each VM takes about 1.3 ms to start. It has two threads: a small one waits until the other is gone with all of its thread locals, because those can wait for another VM too.
- Threads of Rust's standard library are a decision of their own.
