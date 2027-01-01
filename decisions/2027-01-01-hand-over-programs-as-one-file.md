# Hand over programs as one file

Date: 2027-01-01

## Status

Proposed, for issue #17.

## Context

A script with packages and data is a folder, and whoever gets it needs `neoc`. Authors want to hand over one file. It must not get around
[permissions](2026-12-25-allow-scripts-modules-by-name.md), and what cannot work elsewhere should fail before it is shipped.

## Decision

- **Two forms with one format.** `neoc bundle` writes a bundle, and `neoc build` a copy of the running `neoc` with the same bundle behind it.
- **A bundle is read in memory, and never unpacked.** So no path in it can lead to the disk, and there is nothing to clean up.
- **The `require` of scripts finds the files**, when a bundle is made and when it runs. We have no second set of rules for paths and aliases. Each `require` is checked again in the finished bundle.
- **Only a constant name is followed.** Anything else is an error until the author names files with `--include`, because a warning would be read by the author and the failure by the recipient.
- **Data comes through `require`, as a text.** `neoc` has [no library of its own](2026-12-31-install-rusts-standard-library-as-a-package.md), and this needs none.
- **Native modules are refused.** The system only loads a library from a file, so it would have to be unpacked, and a permission would have to be tied to a source that is no folder. That needs a decision of its own.
- **A built program takes no flags of `neoc`**, so its arguments cannot allow anything.
- **A place inside the program says where its bundle is**, which is zero in `neoc`. So `neoc` opens no file to find out, and a program whose bundle is gone fails instead of taking its arguments for those of `neoc`.

## Consequences

- Programs that use Rust's std or Lute cannot be handed over yet.
- A script with data has to be bundled to be tried.
- `bundle` and `build` are commands now. A script with such a name runs as `./build`, as with `install`.
- The format has a version in its first bytes. A later one needs another number, and an older `neoc` then refuses it.
- macOS checks the signature of a program, and we have not tried what it does with one that has more behind it. So `neoc build` refuses to run there.
