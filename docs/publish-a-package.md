# Publish a package

## Files

A package is a public repository on GitHub with files of Luau. `require` starts with its `init.luau` or `init.lua`, at the top or else in `src`.
Without one, scripts load its files one by one.

In `init.luau`, load your own files with `@self` only, as in `@self/file` for the one next to it: Luau does not look at the `.luaurc` next to
an `init.luau`. So one at the top finds the packages that it uses only where it is installed. To try it, load it as a package from another
project. One in `src` finds them in the repository too.

Other files can use names from the `.luaurc` next to them, if they lead to folders inside the package.

## Use other packages

Install each with `neoc install example/plums`, and commit the `loom.config.luau` and the `neoc.lock` that this has written. Projects that use your package read
only the first. The second is for whoever works on the package itself.

Name every package that you load in your `loom.config.luau`. A project may have one that you forgot, but your package does not find it there, and
`neoc install` warns whoever installs yours.

The `name` in `loom.config.luau` is the one that `require` gets in new projects, unless neoc has that alias itself or Luau cannot find something
by it. Then, and without a `loom.config.luau`, it is the name of the repository. If that cannot be used either, `neoc install`
fails, so a repository with the name `lute`, `neoc`, `rust`, `self` or `std` needs another `name`.

## Release a version

```sh
git tag v1.2.0
git push origin v1.2.0
```

Then make a release of the tag on GitHub.

- To try a version before others get it, release `v1.2.0-rc.1` as a pre-release and install it by that version.
- To keep new users from a bad version, mark another one as the latest. Projects that have it already keep it until they name another.
- Never change a release: a project that has locked it gets an error the next time it downloads it. If you turn on GitHub's immutable releases,
  nobody can change one.

## What is left out

GitHub leaves some files out of a release, and neoc does not notice: those of submodules, and what `.gitattributes` excludes. Of files in
Git LFS it has only the pointers, unless you turn on "Include Git LFS objects in archives" for the repository. With `export-subst`
in `.gitattributes`, files can change after the release, which every project that has locked it then refuses.

neoc leaves out symbolic links itself, because not every system has them. Put the file there instead.

## Native modules

A package can also bring native modules, which scripts cannot load yet. [What a release needs for that](../decisions/2026-12-25-lock-packages-and-name-them-in-luaurc.md)
is in the decision.
