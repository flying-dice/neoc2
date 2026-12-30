# 2026-12-30: consultants on what a native package needs of its host

**Asked:** the six consultants: a package lists by name what its library needs of the interface, and the installer and the loader refuse it before any of its code runs. What fails, and what did
their runtimes end up with? What we propose is in [the decision](../decisions/2026-12-30-let-packages-name-what-their-library-needs.md).

**Take**
- All six: the library already says what it needs, so a list by hand is a second truth that drifts. Our release tool takes the names from the built libraries and refuses a manifest that has others.
- Python, Node.js, Deno: the check after loading stays. Python's wheel tags have ["no actual enforcement"](https://github.com/pypa/abi3audit), and wrong ones crash.
- Go, Node.js: refuse, and do not only warn. Go's version was [advisory until 1.21](https://go.dev/doc/toolchain), and npm's `engines` still is.
- Python, Node.js: a name keeps its meaning for ever. What is added later gets a name of its own.
- Bun: filter before the download, and leave the lock file as it is. The host that installs need not be the one that runs, so the loader checks again.
- Deno: the error names the cause and what helps. A host that leaves something out is not the same as one that is too old.

**Leave**
- One number, as Node-API and Lute's [unmerged try](https://github.com/luau-lang/lute/pull/968) have: it needs hosts that differ only in age, and ours also choose what they offer.
- To list what a library needs under `package`, as Lute's `publish` [keeps only fields that it knows](https://github.com/luau-lang/lute/blob/primary/lute/cli/commands/pkg/loom-core/src/publish.luau). `native` with its systems has the same problem today, and both should move together.
