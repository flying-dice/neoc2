# Publish a package

A package is a public repository on GitHub with files of Luau. `require` starts with its `init.luau` or `init.lua`, at the top or else in `src`. Without one, scripts
load its files one by one. For a new version,
push a tag such as `v1.2.0` and make a release of it. In `init.luau`, `@self/file` is a file next to it.

If the package uses others, commit the `loom.config.luau` and the `neoc.lock` that `neoc install` has written. Projects that use your package read
only the first. The second is for whoever works on the package itself. The `name` in `loom.config.luau` is the one that `require` gets in new
projects, unless neoc has that alias itself or Luau cannot find something by it. Then, and without a `loom.config.luau`, it is the name of the repository.

To try a version before others get it, release `v1.2.0-rc.1` as a pre-release and install it by that version. To keep new users from a bad
version, mark another one as the latest. Projects that have it already keep it until they name another. Never change a release: a project that has locked it gets an error the next time it downloads it. If you
turn on GitHub's immutable releases, nobody can change one.

In `init.luau`, load your own files with `@self` only: Luau does not look at the `.luaurc` next to it. So an `init.luau` at the top finds the
packages that it uses only where it is installed. To try it, load it as a package from another project. One in `src` finds them in the repository too.

Other files can use names from the `.luaurc` next to them, if they lead to folders inside the package.

Name every package that you load in your `loom.config.luau`. A project may have one that you forgot, but your package does not find it there, and
`neoc install` warns whoever installs yours.

GitHub leaves some files out of a release, and neoc does not notice: those of submodules, and what `.gitattributes` excludes. Of files in
Git LFS it has only the pointers, unless you turn on "Include Git LFS objects in archives" for the repository. With `export-subst`
in `.gitattributes`, files can change after the release, which every project that has locked it then refuses.

A package can also bring native modules, which scripts cannot load yet. [What a release needs for that](../decisions/2026-12-25-lock-packages-and-name-them-in-luaurc.md)
is in the decision.
