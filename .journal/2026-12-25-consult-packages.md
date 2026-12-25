# 2026-12-25: consultants on packages

**Asked:** exact files for everyone, versions without a solver, names for each package, and an interface for native modules.
What we chose is in [the decision](../decisions/2026-12-25-lock-packages-and-name-them-in-luaurc.md).

**Take**
- The newest version that anyone names, without a solver ([Go](https://go.dev/ref/mod#minimal-version-selection)).
- Checksums for every system in the lock file. npm [lost those of other systems](https://github.com/npm/cli/issues/4828).
- A run that never changes the lock file (Node.js, Bun, Deno, Lute), and checksums that are never optional (Bun).
- Say when a package uses a name that it does not explain. All but Python asked for it: npm's flat folders hid this for years.
- The C library in the name of a system (Python's `manylinux` and `musllinux`). Rust's names have it.
- A `.luaurc` next to an `init.luau` does not count for that file (Lute, tried out). So the one that we write is a folder further out.

**Leave**
- Signatures, for now. A `SHA256SUMS` in the release finds a broken download, not an attacker (Go).
- Refusing a "latest" that is less than a day old (Deno). GitHub's page does not say how old it is, and the API has a low limit.
- A command to take a release back (Go, Python). GitHub's "latest" is what its author marks, so another mark does it.

**For the [native interface](../decisions/2026-12-25-let-native-modules-only-describe-themselves.md)**: a module says which version it needs, and which thread calls it, how long a text lives and what is
kept for each VM must be written down first (Node.js, Bun, Deno, Python).

**Learned**
- Built into `neoc`, the code for downloads made it 7.6 instead of 2.6 MB, and an empty script took about 0.2 ms longer to start: the system has 8,500
  addresses to fill in at the start instead of 3,100. As a program of its own it costs a script nothing.
- The author of a package installs its dependencies too. The aliases for them are in the package then, and hid ours. They are taken out.
- GitHub leads from `/releases/latest` to the tag. That needs neither its API nor an account.
- Tried with `luau`, `luau-analyze`, `luau-lsp` 1.71, Lute 1.0.0 and `neoc` from !17: all find a package, and what that one uses.
