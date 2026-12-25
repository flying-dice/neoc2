# 2026-12-25: the old neoc's packages next to ours

The owner asked to look at what the old neoc does today wherever a design is open. Read, not run:
[packages](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/_docs/packages/neoc.md),
[native modules](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/_docs/native-modules/neoc.md) and `crates/neoc/src/install`.

**The same:** one command with `owner/repository@version`, the latest release without a version, exact versions, public GitHub only, checksums without
signatures, aliases in `.luaurc`, nothing allowed by installing, native modules built for each system.

**Changed to follow it**
- The manifest was a `neoc.toml`. Lute's `loom.config.luau` lets a package such as FlipbookBatteries bring what it uses.
- A package can start in `src`, needs no `init.luau`, and has the name that it gives itself.
- Native modules hand over objects with methods, such as an open database.
- Aliases go into the project's `.config.luau`, if it has one. The old neoc also changes one that computes something, by wrapping it. Ours refuses that.

**Different on purpose**

| The old neoc | Here | Why |
|---|---|---|
| no list of what was installed | `neoc.lock` | everyone must get the same |
| one set of names for the project | one for each package | two packages could not use one name |
| runs the manifest, without libraries | reads it as data | installing runs nothing of a package |
| any tag, branch or commit | releases | [decided](../decisions/2026-12-23-install-modules-as-packages.md) |
| short names for two packages | none | no registry, decided there too |
| mlua, for one version of `neoc` | an interface of our own | decided there too |
| `GH_TOKEN` for GitHub's API | the web pages, which need none | nothing to set up |

**Still missing here:** it allows a native module by its name, and native modules hand over streams that wait.

The licences that the old neoc allows do not include the MPL, so the Luau parser `full_moon` was no choice for the manifest.

Our own small reader for these files was wrong about numbers, escapes and keywords at first. Then 400,000 random tables went through it and through Luau. Whatever it
takes, Luau takes too and reads the same. It refuses more on purpose: names of variables, calculations, and a name that is there twice.
