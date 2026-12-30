# Let packages name what their library needs

Date: 2026-12-30

## Status

Proposed

## Context

[Native modules](2026-12-25-let-native-modules-only-describe-themselves.md) and `neoc` are built apart. The interface grows by new kinds, flags and [functions of `neoc`](2026-12-29-let-native-modules-name-functions-of-neoc.md),
and a `neoc` refuses a library that uses one it does not know. It finds that out from the library, so it has to open it, which already runs code of it. And a user learns it from
a script that fails, after an installation that went well. [The ticket](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/60) asks for a way to say it before.

[The consultants](../.journal/2026-12-30-consult-what-a-native-package-needs.md) know this mostly as a version number.

| Way | For | Against |
|---|---|---|
| **Names of what the library needs** | They say what is missing. They also fit a host that [offers only some functions](2026-12-29-let-a-host-choose-what-it-offers-to-native-modules.md). | A list that can be wrong, and names that stay for ever. |
| The oldest version of `neoc` | One number, as in npm or Go. | Every `neoc` so far is 0.0.1, with and without objects. A program that hosts `luau-vm` has versions of its own. |
| A number for the interface | The library could have it itself, as with Node-API. | It says that hosts differ only in age. |
| Read it from the file of the library, without opening it | It cannot be wrong. | `neoc` would need readers for the files of three systems, and the installer would know it only after the download. |

## Decision

- **A package can say `needs` beside its `systems`:** `native = { systems = { .. }, needs = { "objects", "spawn" } }` in its `loom.config.luau`. The guide has all names.
- **What the first interface had needs no name.** Each later addition that makes an older `neoc` refuse a library gets one, in one table of `neoc-module`. A test fails for a kind or flag without one.
  A function of `neoc` has the name that it has in scripts.
- **A name never changes its meaning.** A new kind of object is not part of `objects`.
- **The installer checks it before it downloads the library.** That holds for a new package, for one from `neoc.lock`, and for one that is there already. The host says what it has when it starts the installer.
- **The loader checks it again before it opens the library,** but after the permission. The host that runs a project need not be the one that installed it.
- **An installed package must have a manifest that `neoc` can read,** or the loader refuses it before it opens the library. The record that `neoc install` leaves tells such a package from a folder that somebody
  has made. That one never needed a manifest, and Lute may take one that is a whole program, so there one that `neoc` cannot read counts as no list.
- **It is an error, and no warning.** It names the package, what is missing, and whether a newer `neoc` helps or the program leaves it out on purpose.
- **Without `needs`, all is as before.** What `neoc` finds in the library itself stays the last word, also if the list is wrong.
- **`native-release` compares the list with the libraries,** and says what to write. So a release that it has staged has the right one.
- **`neoc.lock` does not change.** The list is in the package, whose checksum is locked, so an older `neoc` can use the same lock file.
- **What a library can do without is not in the list,** such as [the number of bytes that it holds](2026-12-30-count-what-native-libraries-hold.md): an older `neoc` does not look for it, and loads the library.

## Consequences

- **A `neoc` from before this ignores the list.** It installs the package, opens the library, and only then refuses it with "needs a newer version of neoc". No package can change that.
- **One list is for all systems of a package.** If only the library for Windows needs something, an older `neoc` on Linux refuses the package too.
- `needs` says nothing about the system, its processor or its C library. Those are in `systems`, with an error of their own, and what runs where is [tested apart](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/41).
- A new kind inside of plain data is seen only in a call, so no list can have it. The interface already forbids those without a flag.
- Whoever releases without `native-release` can forget a name. Then all is as before this decision.
- The reader for `loom.config.luau` moves to `neoc-packages`, because `neoc` reads it too, but only for a native module.
