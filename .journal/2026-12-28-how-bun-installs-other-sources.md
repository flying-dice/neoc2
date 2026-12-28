# 2026-12-28: how Bun and Lute take packages that are not from a registry

Tried with Bun 1.5.0, and read in the sources of Lute 1.0.0.

- **Bun's lock file** has the commit for Git, a `sha512` for an archive from a file or the web, and only the path for a folder.
- **Bun links the files of a folder** (hard links), so a change in the folder is there at once, without an install.
- **For Git, Bun runs the program `git`** with the environment of the user. It tries `https` first and then `ssh`, and accepts the key of a server that
  `ssh` does not know yet (`StrictHostKeyChecking=accept-new`).
- **Bun takes a password in an address**, and writes it into `package.json` and the lock file.
- **Lute needs a table** with the texts `rev`, `source` and `sourceKind` for each dependency, and refuses the whole manifest if one is only a text. It installs only
  the kind `github`; a note in its code says that paths and registries are to come. `rev` can be a tag, a branch or a commit.
- **`git archive` gives other files on another computer** if its user has set `core.autocrlf`, `core.eol` or `tar.umask`, or has Git LFS. With these set on the
  command line, the checksums are the same.
- **A server can refuse to give a single commit** (`git fetch --depth=1 ADDRESS COMMIT`), and none finds one by the start of its name. Then only a full fetch helps.
