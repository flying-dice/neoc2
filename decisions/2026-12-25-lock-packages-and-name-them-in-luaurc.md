# Lock packages, and name them in .luaurc

Date: 2026-12-25

## Status

Proposed

## Context

[Modules are installed as packages](2026-12-23-install-modules-as-packages.md). That left open how everyone gets the same files, how packages find each
other, which commands there are, and how a package is published. The old neoc had one set of names for a whole project and no list of what was
installed, and [both hurt](../.journal/2026-12-23-the-old-package-manager.md). [The consultants](../.journal/2026-12-25-consult-packages.md) were asked.

## Decision

- **Two files, both TOML.** `neoc.toml` names what a project uses, as in `dependencies.pears = "example/pears@v1.2.0"`. `neoc.lock` has every package with
  a checksum of its files, and one for its native module on each system. Lute's `pkg.luau` is a program, and still changes its form.
- **No version ranges.** `v1.2.0` means this version or a newer compatible one, and neoc takes the newest that anyone in the project names, as Go
  does. Compatible means the same up to and with the first number that is not 0. Versions that are not compatible are there side by side.
- **One command, `neoc install`.** Without a package it installs what `neoc.toml` names, with `--locked` without ever changing `neoc.lock`. With one, it adds that
  package or changes its version. Whoever deletes a line in `neoc.toml` and runs it again removes that package, unless another one still needs it.
- **Every package has its own names.** neoc writes them as aliases into a `.luaurc` around the package, and those of the project into the project's. So Luau,
  its checker, editors and Lute find packages without knowing about neoc.
- **Packages are in the project**, in `neoc_packages`, which is not in version control.
- **A version is a tag on GitHub** in a public repository. Its files are those in GitHub's archive of that tag, except links. To publish, push a tag and make a release of it.
- **A native module is a file of the release** for each system, `native-SYSTEM.so`, `.dylib` or `.dll`, by Rust's name for the system. `SHA256SUMS` has their
  checksums, `native.systems` in the package's `neoc.toml` the systems, and `native.luau` the types. It is installed next to those.
- **Checksums, no signatures.** The first install trusts GitHub and the package's author. From then on the lock file refuses anything else.
- **`neoc install` is a program of its own**, `neoc-install`, next to `neoc`, so that scripts start without the code for downloads.

## Consequences

- A fix in a package reaches a project only when somebody names the new version.
- Two versions of a native module can be in one process. Its author must not count on being there once.
- A tag can be moved and a repository deleted. The lock file notices the first if that changes the files, and nothing helps against the second but a copy. GitHub's
  [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) rule out the first. Authors should turn them on.
- Luau looks for a name that a package does not explain in the project, and neoc does not notice. Such a package works only where the project has that name too.
- When packages change, neoc asks again about an older version that somebody names but nobody gets. If that one is gone from GitHub, it fails.
- If `neoc install` itself is killed, a folder `.neoc-install-…` stays behind, and a project can be changed in part. Running it again repairs that. The files of the
  user are there at every moment, and a package is there completely or not at all.
- All of the project must be on one disk, also `neoc_packages`. neoc moves files into place, and fails otherwise.
- Two runs in one project at once change it one after the other, by a lock on `neoc_packages/.lock`, a file that stays. The second one stops if the first has changed
  `neoc.toml`, `neoc.lock` or `.luaurc`, or has installed what the second was about to, and must be run again. A network drive without locks does not keep them apart.
- `.luaurc`, `neoc.toml`, `neoc.lock`, `neoc_packages` and the folders in that cannot be links, so that no project changes files elsewhere.
- neoc checks a package when it gets it, and not again on later runs, as Cargo does with a crate that it has unpacked. Whoever has changed or deleted files in
  `neoc_packages` deletes the folder and runs `neoc install`.
- Every alias of a project that leads into `neoc_packages` belongs to neoc, which removes it if no package has that name.
- A project with a `.config.luau` must move its settings to a `.luaurc`, because Luau does not take both, and neoc does not change a program.
- `neoc` and `neoc-install` must be shipped together.
- A native module that needs a newer C library than the system has fails when a script loads it, not when it is installed.
- Open: other hosts than GitHub, and private repositories. How a script calls a native module is
  [a decision of its own](2026-12-25-let-native-modules-hand-over-only-data.md).
