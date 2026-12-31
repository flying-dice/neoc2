# Let native modules take any value

Date: 2026-12-30

## Status

Proposed.

## Context

A function such as `std::mem::drop` or `std::mem::forget` does nothing with its argument but take it. In bindings, it takes `Anything` of `luau-vm`: any value of a script, of which an
object is gone for the script then. A native module could not offer such a function, as
[it only got items](2026-12-29-pass-values-that-a-script-chooses-to-native-modules.md). The object can be one of the library, of another one or of `neoc`, and a library can only free its own.

| Way | Why not |
|---|---|
| Persistent references to values of the VM, which the library can have | The library would call into `neoc` to use and release them, on the right thread, and a reference could outlive its VM. A function that only takes a value needs none of this. |
| `neoc` hands the library a function that frees the value | It breaks the rule that a library calls nothing of `neoc`, and an unwinding or a later call would have to be handled. |

## Decision

- **One declared kind, `ANYTHING`,** for an argument of the second interface. The payload is null if the script passed no object. Else it points to a 0, and the library writes 1 there if it
  has dropped the value. The library learns nothing else about the value.
- **`neoc` keeps the object.** It takes it from the script from the start of the call. Once the function has returned, it frees it if there is a 1, and never if there is still a 0, which is
  `std::mem::forget`.
- **`neoc-module` has `Anything`,** which writes the 1 when it is dropped. It is only there for the call, so a library cannot keep one.
- **It counts as an object that the function takes:** only on the thread of the script, not in an `Either`, and not beside an argument that the library can refuse.
- **Generated modules name `Anything` of `neoc-module`** where bindings name that of `luau-vm`.

## Consequences

- `std::mem::drop` and `std::mem::forget` are in a native module of std. `neoc` leaves `forget`, `ManuallyDrop::new`, `MaybeUninit::new` and `Box::into_non_null` out of its own `@rust/std`,
  because [a script could fill the memory with them](https://github.com/flying-dice/neoc2/blob/9b364e3d47ab94dfc8e693cd0850bf454da17938/requirements/features/005-use-rusts-standard-library.feature). A generated module has them all, so a package of std must leave them out itself.
- An older `neoc` refuses a library that uses it when it loads it. A package [names it](2026-12-30-let-packages-name-what-their-library-needs.md) as `anything`.
- A panic in the destructor of an object that is freed this way does not reach the script, whereas a linked function raises it.
