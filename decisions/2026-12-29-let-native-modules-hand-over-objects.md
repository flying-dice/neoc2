# Let native modules hand over objects

Date: 2026-12-29

## Status

Proposed

## Context

[Native modules](2026-12-25-let-native-modules-only-describe-themselves.md) pass only plain data. A package that opens a database has to hand the script
something that stays open, has methods, and is closed in the end. That decision expected objects "as a new kind". But a function describes each argument by a number
only, with no place for the type of an object, and what is behind `neoc_module_v1` must never change.

[The consultants](../.journal/2026-12-29-consult-objects-of-native-modules.md) say that most mistakes elsewhere were about who frees an object, when, and on
which thread. [Asked again about that alone](../.journal/2026-12-29-consult-who-owns-an-object.md), all six chose the same of three ways:

| Way | For | Against |
|---|---|---|
| **Objects stay on the VM's thread** | No call can be stopped midway, and nothing is used or freed elsewhere. | A slow method holds up the script, and no deadline can end it. |
| A share for each call on another thread | Slow methods hold up nobody. Several can read one object. | Authors have to promise that a type is safe on several threads, and `neoc` cannot check that. An object is freed on any thread. Its memory is counted while the VM runs. |
| The same, for one call at a time | No such promise about several readers. | Two calls that only read are an error, or not, depending on when they come. The rest is as above. |

[The stories](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/40) need objects with methods and clear rules for who owns them. How `neoc` does things at the same time is settled in milestone M4.

Other ways to say the type of an object:

| Way | Why not |
|---|---|
| New kinds in v1, with the type only in the value | `neoc` knows the type of a result, but not which one a function wants. The library would have to check, and Node.js shows that authors leave that out. |
| A flag in v1 that gives `parameters` another layout | v1 allows a flag to change what `call` is. A second meaning for a list is harder to check, and the library still has no place for its types. |
| A number for each object, in plain data | It fits v1 today. But nothing frees what a script forgets, and any number passes for an object. |
| Change what is behind v1 | It breaks libraries that exist. |

## Decision

- **A second symbol, `neoc_module_v2`,** leads to the module and a table of object types: a name, methods, flags, and a function that frees an object.
  An argument or result that is an object names its type in this table.
- **v1 stays as it is, and `neoc` keeps loading it.** A library has both symbols, and `neoc` takes v2 if it is there. `neoc-module` makes them from one description, so they cannot differ.
  In v1, an object is a new kind, which no v1 `neoc` knows. So an older `neoc` loads a module without objects, and refuses one with them by the error that it already has: "'open' needs a newer version of neoc".
  `neoc` refuses a flag or kind in v2 that it does not know with the same error, and a library with neither symbol with the one for that. Tests load a library of each kind, and give the v1 part of one
  with objects to the loader for v1, which stays as it is.
- **An object never leaves the thread of its VM.** Only functions without the flag for another thread can take, use or return one. `neoc-module` does not compile anything else, and `neoc`
  refuses a library that says otherwise when it loads it. So an object need not be safe for several threads, and a library in C promises nothing about that.
- **`neoc` owns the handle, and the library only the value.** Before each call, `neoc` checks the type, whether the call uses the object twice in a way that Rust forbids, and whether it is
  gone, with the errors of [its own objects](2026-12-23-let-use-of-an-object-end-its-loans.md). A type is the same only within one library.
- **A function can read an object, change it, or take it.** One that takes it is how a script closes something, as in `database:close()`. After that, use of it is an error that names this function.
- **An object is freed exactly once.** `neoc` first reads all arguments, then marks the handle as gone, and only then gives the object away or frees it.
  A result has the object apart from what the `free` of v1 is for, so that never frees an object. Only the end of the process may leave an object that nobody has freed.
- **A result can point into an object** until `neoc` has copied it. The call has its arguments until then.

Who frees an object, always on the VM's thread:

| What happens | Who frees it |
|---|---|
| The script forgets it, or the VM ends | `neoc` |
| A function takes it, whether it returns, fails or panics | The function |
| Another argument of the call is wrong | Nobody: the script still has it |
| A function made it, and Luau has no memory for the handle | `neoc`, with the result |

Why nothing else can happen:

| Case | What happens |
|---|---|
| Two functions on other threads read one object | `neoc` has refused the library. In one call, an object can be there twice to be read, but not to be read and changed. |
| A request is stopped, or a script reaches its limit, during a call | The call returns first, and its result is copied. Then the script is stopped. The object is garbage if nothing else has it. |
| The collector runs during a call | The handle is an argument on Luau's stack, so it stays until the result is copied. The library cannot call Luau. |
| The VM ends during a call | It cannot: it ends on its own thread, which is in the call. |

## Consequences

- **A slow method holds up the whole script,** with all its requests, and no limit can end it, as for every function without the flag. A module that needs long for something offers a function with
  the flag that opens what it needs itself and returns plain data. The guide says so.
- **A stream that waits on another thread is not possible yet.** The [decision on native modules](2026-12-25-let-native-modules-only-describe-themselves.md) describes one as an object with a method that blocks until the next part is there. As such it would hold up the script.
- **Other threads can come later without a third symbol:** a flag of a type says that it is safe there, and each call then gets a share of the object, as in the second way above. Types without it stay as they are now.
  [The journal](../.journal/2026-12-29-consult-who-owns-an-object.md) has the rules that such a share needs.
- There are two entry points to keep. New flags do not need a third.
- Two libraries never share a type, also not one of the same crate: each has its own copy, built apart, so its layout can differ. A `Duration` that one
  library hands over is refused by another. Bindings that are built into `neoc` can share theirs. Whoever moves such bindings into libraries of their own
  has to convert values between them, or keep those that share types in one library.
- An object that needs an async runtime, such as a socket of tokio, needs one that lives as long as the object. A runtime for each call is not enough.
- The memory of an object does not count for the limit of the script, as for `neoc`'s own objects. Unlike those, it also makes `neoc` collect no garbage: a library has an allocator of its own, and Luau
  only sees a small handle. So a script that opens large objects in a loop and forgets them can fill the memory of the process. It must close them, and the guide says so. [A later decision](2026-12-30-count-what-native-libraries-hold.md) changes
  that for a library that says how much it holds.
- Scripts cannot loop over an object of a library yet, as they can over a `BTreeMap` of `@rust/std`. A flag of a function can say later that it gives
  the next entry.
- An object cannot go to another VM.
- `neoc-module` catches a panic of the function that frees an object. One panic can still end the process, as anywhere in Rust: that of a destructor while another panic unwinds. A function that has
  taken an object and panics can cause it, if the object panics when it is dropped. [`Object::into_inner`](../crates/luau-vm/src/object.rs) of `luau-vm` has the same limit.
- An older `neoc` cannot load a module with objects, not even for its other functions.
- A program that hosts `luau-vm` and builds a module in, as NeoCloud does with its database, goes on with v1 until it wants objects.
- An `Option` of an object is not possible yet, neither as an argument nor as a result.
- A slow close holds up the script if it is left to the collector. The guide tells authors to offer a function that takes the object.
- What borrows from an object of a library, such as a row of an open query, is not possible yet.
