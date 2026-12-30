# Count what native libraries hold

Date: 2026-12-30

## Status

Proposed

## Context

Luau's collector sees only a small handle for each object of Rust. For its own objects, `neoc` counts what the program allocates, and collects when that has
grown a lot. [A library has an allocator of its own](2026-12-29-let-native-modules-hand-over-objects.md), so what it holds is not in that count. The same script, with the same crate
linked and installed, makes 300 objects of 1 MB and forgets them: linked, at most 64 are there at once, and installed, all 300.

[The ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/58) asks that a crate behaves the same in both.

| Way | For | Against |
|---|---|---|
| **The library has a number that `neoc` reads** | The library still calls nothing of `neoc`. An allocator can keep the number, so generated libraries need nothing from their crate. | It is one number for the whole library. It does not say which objects hold how much. |
| A function of each type that says how much an object holds | It tells objects from caches. | A generated library cannot know it for the types of another crate. In Bun, such functions counted the same bytes several times. |
| The library calls `neoc` for each change, as in Node.js and Deno | `neoc` knows at once. | It breaks [what the owner has accepted](2026-12-25-let-native-modules-only-describe-themselves.md): a library never calls `neoc`. |
| A flag of a type or function | It is in the description. | An older `neoc` refuses a library with a flag that it does not know, although it could do without this. |

## Decision

- **A library can have a third symbol, `neoc_module_held_v1`.** It returns the address of a number: how many bytes the library holds now. `neoc` only reads it.
- **`neoc` adds its changes to the count that it already has.** Everything else is as for linked objects: when a collection is due, and that each VM collects only its own garbage.
- **Each library counts once, however many VMs load it.** The last value that `neoc` has seen is kept once for the process. A VM swaps in the new one atomically and adds the difference, so two VMs
  on two threads add each change once, and neither takes it from the other: both read the same count. Only the threshold is each VM's own. When a VM ends, its objects are freed and the number falls.
- **`neoc` reads it where it already asks whether a collection is due:** before a call or loop that has an object, before it makes a handle, and after a collection. That is so for linked
  objects too, so an installed object that is gone delays no collection of theirs. Other calls pay nothing.
- **`neoc-module` has the allocator that keeps the number,** the same one that `neoc` uses. `export!` makes the symbol, and the author installs the allocator, because a
  program can have only one. Generated libraries install it, unless the crate or one that it uses has a global allocator already. Such a crate can wrap its own in `neoc_module::Counting`.
  `module-bindgen` looks for that allocator in a debug build. If a crate has it only in release builds, the author uses `--release`.
- **An author can add bytes that the allocator does not see,** such as those of C code or a memory map. [Four of the six consultants](../.journal/2026-12-30-consult-memory-of-native-libraries.md) named that gap first.
- **It says when to collect, and is no limit.** No script is stopped for it. The limit for the memory of a script does not count it, as it does not count what linked objects hold.

Nothing that exists changes:

| Library | `neoc` | What happens |
|---|---|---|
| without the symbol | with this change | It works as before, and its objects still cause no collection. |
| with the symbol | older | It works as before: that `neoc` does not look for the symbol. |
| with the symbol, without the allocator | with this change | The number stays 0, so it is as without the symbol. |

## Consequences

- A library that was built before has to be built again to get this. One whose crate is linked into a host too, such as `sqlx-module`, cannot install the allocator in that crate.
- A crate that installs a global allocator itself, and does not wrap it, stays as before: its library works, and its objects cause no collection. The report of `module-bindgen` says so.
- **What stays as with linked objects:**
  - A collection comes when the process holds 64 MB, and later when it holds twice as much as after the last one, but at least 64 MB more. A script that must hold less closes its objects.
  - The number has caches and pools of the library in it. If those grow, a collection can find nothing. If they are large and stay, the next one comes later.
  - The count is for the process. So a VM can collect because another one holds much, and find nothing of its own.
  - If two VMs allocate at the same time, what one has forgotten also raises what the other waits for. Each still collects its own, but no fixed number says how much can be there at once.
  - A VM that runs no script, or uses no objects, collects nothing, whatever it holds.
  - C code inside of a library counts only if the author adds it.
- What other threads of a library allocate is seen at the next use of an object.
- `neoc` trusts the number, as it trusts all of a library. A wrong one makes it collect too often or too late, for all VMs of the process.
- A limit for what a script holds in libraries would be something else: it needs to know which VM each byte belongs to, and this number cannot say that.
