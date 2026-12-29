# Lock packages, and name them in .luaurc

Date: 2026-12-25

## Status

Accepted by the owner on 2026-12-28: "Yes fine". A few minutes later the owner changed where packages come from: "It should work like bun does where you
can install from file http or later a registry", with an example of a `package.json` for Bun. "Other sources" below is about that, and the owner has not looked at how it is done yet.

## Context

[Modules are installed as packages](2026-12-23-install-modules-as-packages.md). That left open how everyone gets the same files, how packages find each
other, which commands there are, and how a package is published. The old neoc had one set of names for a whole project and no list of what was
installed, and [both hurt](../.journal/2026-12-23-the-old-package-manager.md). [The consultants](../.journal/2026-12-25-consult-packages.md) were asked.
Where nothing speaks against it, this follows [what the old neoc does today](../.journal/2026-12-25-compare-packages-with-the-old-neoc.md), as the
owner wants for every open design. At the owner's request, [a panel of experts](../.debates/2026-12-25-packages.md) then argued both sides and decided what is here.

## Decision

- **The manifest is `loom.config.luau`**, as in the old neoc and Lute 1.0.0, so packages made for those bring what they use. neoc reads it as plain data
  and never runs it. A project that computes something there is refused.
- **`neoc.lock` has what everyone gets**: every package with a checksum of its files, and one for its native module on each system.
- **No version ranges.** `v1.2.0` means this version or a newer compatible one, and neoc takes the newest that anyone in the project names, as Go
  does. Compatible means the same up to and with the first number that is not 0. A pre-release such as `v1.3.0-rc.1` counts as any
  other version once somebody names it, so it also replaces `v1.2.0`. Versions that are not compatible are there side by side.
- **One command, `neoc install`.** Without a package it installs what the manifest names, with `--locked` without ever changing `neoc.lock`. With one, it adds that
  package or changes its version. Whoever deletes a line in the manifest and runs it again removes that package, unless another one still needs it.
- **Every package has its own names.** neoc writes them as aliases into a `.luaurc` around the package, and those of the project into the project's. So Luau,
  its checker, editors and Lute find packages without knowing about neoc.
- **Packages are in the project**, in `neoc_packages`, which is not in version control.
- **A version is a tag on GitHub** in a public repository, unless the package comes from [another source](#other-sources). Its files are those in GitHub's archive of that tag, except links. To publish, push a tag and make a release of it.
- **A native module is a file of the release** for each system, `native-SYSTEM.so`, `.dylib` or `.dll`, by Rust's name for the system. `SHA256SUMS` has their
  checksums, `native.systems` in the package's manifest the systems, and `native.luau` the types. It is installed next to those.
- **Checksums, no signatures.** The first install trusts GitHub and the package's author. From then on the lock file refuses anything else.
- **`neoc install` is a program of its own**, `neoc-install`, next to `neoc`, so that scripts start without the code for downloads.

## Consequences

### Versions

- A dependency on a branch or a commit is no version, so nothing newer replaces it. neoc gets it with Git, as [another source](#other-sources).
- A fix in a package reaches a project only when somebody names the new version.
- A version that somebody names only needs a tag, not a release. As any other, it can still give way to a newer compatible one. GitHub tells the two apart only in its API, which allows few questions
  without a token.
- A tag can be moved and a repository deleted. The lock file notices the first if that changes the files, and nothing helps against the second but a copy. GitHub's
  [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) rule out the first. Authors should turn them on.
- When packages change, neoc asks again about an older version that somebody names but nobody gets. If that one is gone from GitHub, it fails.
  `neoc.lock` has no checksum of it. If its tag was moved, it can ask for other packages than before, which the changes in `neoc.lock` show. Go keeps checksums of
  these too, which would make the file longer for something that whoever reviews it sees anyway.

### Other sources

[Bun](https://bun.com/docs/pm/cli/install) takes a folder, an archive from a file or the web, and any Git repository. neoc takes the same, by the same texts:
`file:../pears`, `https://example.com/pears.tgz`, `git+ssh://git@example.com/pears.git#v1.0.0`, `git@example.com:pears.git` and `github:example/pears`. What follows was tried
with Bun 1.5.0.

| Source | `bun.lock` has | `neoc.lock` has |
|---|---|---|
| Git | the commit | the commit, and a checksum of the files |
| archive | a checksum of the archive | a checksum of the files |
| folder | only the path | only the path |

- **In the manifest, these are texts**, as `pears = "git+https://example.com/pears.git#v1.0.0"`. Lute's form is a table with `rev`, `source` and `sourceKind`, all of them needed, and Lute 1.0.0
  installs only the kind `github`. A folder or an archive has no `rev`. So releases on GitHub keep Lute's form, and Lute refuses a manifest that names anything else, whatever form that has.
  Its own code has a note that paths and registries are to come. When it has a form for them, neoc should take that too.
- Lute takes a branch or a commit as `rev`, and neoc does now too, and writes it so. It is exactly that one: `1.2.0` was read as the release `v1.2.0` before, but Lute asks GitHub for the tag `1.2.0`.
- **`github:example/pears#v1.2.0` is the release** `example/pears@v1.2.0`. Every other `#`, or none, means the Git repository. Bun starts at the main branch without a `#` too.
- **Only releases have versions that replace each other.** Everything else is there once for each way to name it.
- **`neoc install SOURCE` again takes what is there now**, as a newer commit of a branch. Without a source, everybody gets what is locked. An archive that has changed is refused then.
- **A folder is copied**, and again when its files have changed. Bun links the files, so a change is there at once. A copy keeps the folder as it is: its packages need a `.luaurc` around them.
- **Only files are copied from a folder**, with the folders that they are in, so an empty folder is not there. `neoc install` names what is neither, such as a link, but does not look at what a link leads to. A file or folder whose name is not in Unicode is refused.
- **On a Windows network share**, a folder or an archive is `file:////server/share/pears`, as in [RFC 8089](https://www.rfc-editor.org/rfc/rfc8089#appendix-E.3.2).
- **neoc runs the program `git`**, as Bun does, so private repositories work with the keys and passwords that `git` and `ssh` have. neoc never sees them. Unlike Bun, it does not accept the key of an unknown server by itself, and refuses an
  address with a password in it, which Bun writes into both files. What is behind a `?` can be a token too. It is kept, because the address needs it, and never shown.
- A package calls itself what it likes, so another one can get a name that is there. Of two repositories on GitHub, neoc refuses the second. Otherwise the new one takes the place, as in Bun, because
  it is often only another address, and `neoc install` says so.
- Files from Git are those of the commit alone. What `export-subst` in `.gitattributes` would write into them depends on the branches and tags that are there, so it stays as it is. Attributes that a user has set for all repositories do not count.
- If a project is inside of a folder that it uses, as an example in a package, the package is there without that project.
- A `..` in a path leads out of the folder before it, also if that is a link.
- A package can only name a folder or a file if it is a folder itself. Otherwise a package from the web could copy files of whoever installs it.
- A package can name any address, and `neoc install` asks it. That is so in Bun too.
- **Native modules come only with releases on GitHub.** A package from elsewhere that has some is refused.
- A registry would be another text, such as `npm:` in Bun. Such a text is refused until then.

### Names

- `neoc install example/pears` calls a package by the name in its manifest. If neoc has an alias with that name itself, as for `@lute`, it takes the name of the
  repository. A manifest can still name a package `lute`. Then it is installed, but gets no alias. Only the types of `@rust/std` get theirs, by the
  name `rust` in the manifest of the project: [they are a package](2026-12-23-install-modules-as-packages.md), and the module comes with neoc.
- neoc does not look outside of a package for a name that this does not explain, and `neoc install` warns about one that it sees in a `require`. Luau's checker and
  editors do look there, so they can accept what neoc refuses. Tests and examples in a package can cause warnings that matter to nobody.
- Every alias of a project that leads into `neoc_packages` by a relative path belongs to neoc, which removes it if no package has that name.
- If the project's settings are in a `.config.luau`, the aliases go there, as in the old neoc. One that computes something is refused, because neoc does
  not run it.

### What happens to the project

- If `neoc install` itself is killed, a folder `.neoc-install-…` stays behind, and a project can be changed in part. Running it again repairs that. The files of the
  user are there at every moment, and a package is there completely or not at all.
- neoc notices if somebody changes `loom.config.luau`, `neoc.lock` or the file with the aliases while it prepares. Only a save in the moment between keeping the old file and
  putting the new one in its place is lost: no call that every system has does both. The same is true in the moment in
  which a run that failed puts a file back.
- All of the project must be on one disk, also `neoc_packages`. neoc moves files into place, and fails otherwise.
- Two runs in one project at once change it one after the other, by a lock on `neoc_packages/.lock`, a file that stays. The second one stops if the first has changed
  `loom.config.luau`, `neoc.lock` or the file with the aliases, or has installed what the second was about to, and must be run again. A network drive without locks does not keep them apart.
- `.luaurc`, `.config.luau`, `loom.config.luau`, `neoc.lock`, `neoc_packages` and the folders in that cannot be links, so that no project that somebody downloads changes files elsewhere.
- Whoever can write to the project while `neoc install` runs is trusted. neoc looks for links and then acts, and does not notice one that somebody
  puts there in between, which can lead it to read, move or delete files elsewhere with the rights of whoever runs it. So do not run it in a folder where people
  write whom you do not trust. They could also change the scripts that you run there. Only handles of folders would change this, and Rust's library has them for some systems only.
- A file that neoc changes is a new file in the place of the old one, with the same owner, group and permissions, but without access lists. If
  neoc cannot keep the owner, because the file belongs to somebody else, it changes nothing. On Windows the new file
  gets those of the project's folder. Whoever keeps a file with aliases from others by an access list must set that again.
- neoc checks a package when it gets it. Later runs only look whether its folder and its native module are there, and not into its files, as Cargo does with a crate that it has unpacked. Whoever has changed or deleted files in
  `neoc_packages` deletes the folder and runs `neoc install`.
- Everything in `neoc_packages` belongs to neoc, which can replace or delete it at any time.

### Native modules

- Two versions of a native module can be in one process. Its author must not count on being there once, and `neoc install` warns when it writes a second one into `neoc.lock`.
- A native module that needs a newer C library than the system has fails when a script loads it, not when it is installed.

### Everything else

- Lute has renamed the manifest to `pkg.luau` after 1.0.0, [says a change there](https://github.com/luau-lang/lute/pull/1415). When neoc moves to a newer Lute, this needs a new look.
- `neoc` and `neoc-install` must be shipped together.
- Open: a registry. How a script calls a native module is
  [a decision of its own](2026-12-25-let-native-modules-only-describe-themselves.md).
