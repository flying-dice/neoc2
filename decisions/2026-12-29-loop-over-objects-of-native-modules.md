# Loop over objects of native modules

Date: 2026-12-29

## Status

Proposed.

## Context

[Objects of native modules](2026-12-29-let-native-modules-hand-over-objects.md) have methods, but scripts cannot loop over one, and a function cannot
return an `Option` of one. Both work for [values of Rust that are built into `neoc`](2026-12-25-loop-over-rust-values-with-rusts-iterators.md). That
decision also left open what happens when a script passes an object of one library to another one, such as a `Duration`.

An iterator borrows from the object that it goes over. So the question for a loop is who ends it before the object changes or is freed.

| Way | Why not |
|---|---|
| The library gives all entries at once, as a list | Copies a whole map for a loop that stops at the first entry. |
| The script calls `next` on an object that is an iterator | It would point into another object, and `neoc` would not know of it. |
| A new field in `ObjectType` | The types lie one after another in a list, so an older `neoc` would read a longer one wrongly, without an error. |

For an object of another library:

| Way | Why not |
|---|---|
| Pass the pointer if the types have the same name | Each library was built apart, so the layout can differ. That is undefined behaviour. |
| `neoc` converts it, by functions that both libraries offer for it | A function that changes its argument would change a copy, and one that takes it would leave two. The libraries must agree on a name and a form for each type. |

## Decision

- **A loop is two functions with flags,** so no struct changes. `STARTS_LOOP` is on a method that reads its object and returns another object, the iterator. `NEXT`
  is on the only method of the iterator's type, which changes the iterator and returns the next entry, or `NOTHING` at the end. Scripts see neither as a method.
- **`neoc` ends a loop, never the library.** The iterator keeps the object borrowed. A function that changes or takes the object first frees all iterators over it, and the next step of
  each such loop is an error that names the function. An object that is freed frees them before itself. This is what `neoc` does for its own objects.
- **No script gets the iterator,** so it cannot go to another function or outlive the object.
- **An entry is never `nil`,** as Luau would end the loop there. `neoc-module` does not compile an iterable type with an entry that can be, and `neoc` refuses the library.
- **An `Option` of an object is a new declared kind, only for a result.** As an argument, it stays out.
- **An object of another library is refused, and the error says that this is the reason.** Scripts convert by value, with functions that both have:
  `timer.Duration.from_secs_f64(theirs:as_secs_f64())`.
- **`==` compares which object it is, and not its value,** also for two equal `Duration`s. That is so for `neoc`'s own objects too. To compare values as Rust does would be a decision of its own, for both.

## Consequences

- An older `neoc` refuses a whole library with a loop or an `Option` of an object when it loads it: "'..' needs a newer version of neoc".
- Each step is a call into the library.
- Luau's checker cannot tell the types of two libraries apart if they say the same. The error comes when the script runs.
- What a script chooses, such as the keys of a `BTreeMap`, has a type of `luau-vm`. So containers stay out until a library has such a type of its own.
- [Generated modules](2026-12-29-make-native-modules-from-the-plan-of-a-crate.md) loop as the bindings do, where each entry is one value. The orphan rule does
  not let the library implement `IntoIterator` for a type of another crate, so it does that for a reference to its wrapper, and passes the reference on.
  A loop that only some systems have is only compiled for those.
