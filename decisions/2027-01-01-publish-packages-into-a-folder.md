# Publish packages into a folder

Date: 2027-01-01

## Status

Proposed

## Context

Authors had to make a release by hand, and learned from their users if it was broken. Issue 18 asks for commands that check, build and publish a package. There is no registry yet,
which is issue 30. `neoc install` took archives from anywhere, but native modules only from a release on GitHub.

## Decision

- **`neoc package publish` writes a folder for each version:** an archive, a library for each system, and `SHA256SUMS`. Libraries have the names that they have in a release on GitHub.
- **`neoc install` takes the libraries beside an archive on this computer.** They stay out of the archive, as before, so the rule against libraries among the files of a package holds. `neoc.lock` has their checksums in the form that it has for releases. If `SHA256SUMS` names an archive, it must be this one. A list for the libraries only, as authors write by hand for GitHub, is still taken.
- **The archive has no version in its name, only its folder has.** Scripts are allowed a native module by the name of the archive, and a permission should not change with each version.
- **Another library is another source for an answer at the terminal.** The id of an installed archive counts the checksums of its libraries. Two archives of one name with native code are refused in one project, as two repositories are.
- **Checking uses the code of the installer** on the archive that is published, and `native-release` for libraries. Neither loads a library. Only `build` runs code of the package.
- **Cargo and `gh` are programs of the author.** `neoc` starts them only for `build` and `--github`.
- **With `--github`, the tag must have exactly the files that were checked,** because an installation takes them from the tag. Both are on github.com, whatever `NEOC_GITHUB_URL` and `GH_HOST` say: a mirror for downloads can be stale, and nobody should publish to it by accident. So there is no publishing to another GitHub server.

## Consequences

- `neoc package` is a command now, so a script with the name `package` runs as `./package`.
- An older `neoc` refuses an archive with native modules, and says that they come only from GitHub.
- All files of the folder are published, also those that Git ignores. Issue 31 decides which ones belong to a package. Until then, `check` lists them.
- An archive on the web still cannot have native modules.
- What a library needs is taken from the record of its build. A wrong record is found only when a script loads the library.
