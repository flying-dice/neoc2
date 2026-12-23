# 2026-12-23: what the old neoc's package manager teaches

Read, not run: [`neoc install`](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/_docs/packages/neoc.md) as it shipped, and a later [study](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-package-manager-poc) of
509 scenarios that was never built into neoc. [The decision](../decisions/2026-12-23-install-modules-as-packages.md) says what we take.

**Worked**
- Everything is checked before the project is touched: checksum, system, processor, interface version, and that the library needs nothing else.
- An error names what there is: "no binary for macos_arm64 (it has: linux_x64)".
- The types of the runtime are a package with the runtime's version, in a release of their own that holds nothing else.

**Hurt**
- One set of names for the whole project: two packages could not use one name for different things, nor need two versions of a third.
- A `.luaurc` that a package had for its own development hid the project's aliases from the package's files.
- No list of the exact files and checksums that were installed, so another machine could get something else.
- The manifest was Lute's, and Lute changed its name and form (`loom.config.luau`, then `pkg.luau`).
- No native modules on Windows. That came from mlua, which we no longer use.

**To settle before building it**, with the consultants: the interface between `neoc` and a native module, whose manifest to use, which hosts besides
GitHub, a lock file and version ranges (the study has both), how packages find each other, and whether to ask before native code runs.
