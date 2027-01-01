---
title: Hand over a program
description: Choose a portable bundle or a standalone executable for a Luau program without native modules.
editorial:
  status: existing
  kind: procedure
  section: Scripts and packages
  audience: Luau developers
  reviewer: luna
---

# Hand over a program

Two commands make one file of a script and all that it needs. [These scenarios](../requirements/features/040-hand-over-a-program.feature) test them.

| | `neoc bundle main.luau` | `neoc build main.luau` |
|---|---|---|
| Build on | Any supported system | Linux or Windows only |
| Makes | `main.neoc` | The program `main`, or `main.exe` on Windows |
| For | Anyone with `neoc`, on any system | Anyone with the same kind of system and processor as yours, without `neoc` |
| Runs as | `neoc main.neoc ARGUMENT...` | `./main ARGUMENT...` |
| Flags of `neoc` | In front of the file, as for a script | None. All arguments are for the script, also `--help` and `-A`. |
| Size | That of its files | That of its files and of `neoc` |

**Both commands require a program without native modules.** So a program that uses `std`, `@lute` or any other [package with one](publish-a-package.md) cannot be handed over like this. Both
commands say so, and make no file.

## What gets in

- **The script, and each file that a `require` names as a constant**, as in `require("./price")` and `require("@pears")`, also in packages. Nothing else of a package gets in.
- **The `.luaurc` and `.config.luau` with the aliases that are used**, as they are. Look into them if they have anything that others should not see.
- **Data that you name with `--asset`**, a file or a folder. A script gets the content of a file as a text, by its whole name:

  ```luau
  local fruits = require("./data/fruits.json")
  ```

  ```sh
  neoc bundle main.luau --asset data
  ```

  This only works in a bundle or a built program. Run from its folder, the same script does not find `./data/fruits.json`, so bundle it to try it.
- **Luau files that you name with `--include`**, for a `require` whose name only the running program knows, as in `require(name)` and `pcall(require, "./plugin")`.

Such a `require` is an error unless you name files with `--include` or `--asset`. For data alone, as in `require("./data/" .. name .. ".json")`, `--asset data` is enough.
You then get a note for each such place: `neoc` cannot tell whether you have named all. The name can also have an alias, as in `"@plugin"`: the `.luaurc` or `.config.luau` with it
gets in too, if it is in the folder of the program. One above that folder is left out with a note. `--root` can name a folder that has both.

The source of a script can have any bytes, also ones that are not UTF-8, and gets in as it is, except for a first line that starts with `#!`.

Write `./-name` for a file whose name starts with `-`, also behind a flag such as `--output`. Otherwise it counts as a flag.

The command lists what got in. Nothing is taken from the environment, and no path outside of the program is written down. What starts with a dot in a folder of data, such as `.env`, is left out with a note.
**A bundle is not encrypted**: whoever has the file can read all of it, so put no passwords into it.

## What is refused

Before anything is written, each `require` is followed twice with the `require` that scripts have: on your disk, and in the bundle, where the disk is out of reach. You get all problems at once:

- a module that is missing, or a file with a mistake in it
- a native module
- a file outside of the folder of the program. That is the nearest folder around the script with a `loom.config.luau` or `neoc.json`, or else the folder of the script. `--root` names another one.
- an alias for a whole path or for `~`, which the recipient does not have
- a link, and a name that is written in other upper and lower case than that of the file
- a path that does not work on every system, such as one with a `:` or `\`
- more than 10,000 files, 32 MiB in one file, or 256 MiB in all

A file that is already there stays, unless you say `--force`. A file of the program itself always stays.
Without `--force`, the folder of the result must be on a file system with hard links, which FAT and exFAT do not have. There, use `--force`, or write the file elsewhere and copy it.

`neoc` does not find each way to load something: `getfenv().require("./price")` is one that it misses. That `require` fails when the program runs.

## For whoever gets it

- **`neoc bundle --show main.neoc` lists what is in a bundle**, and runs nothing.
- **It needs no permission.** Without a native module, a program can calculate, load what is in its file, and print. It does not find any file around it, with `-A` neither. `NEOC_ALLOW` counts as for a script, and there is nothing
  that it could allow.
- **It never unpacks anything**, and runs from any folder, also one that is read-only.
- **The status** is [that of the script](command-line.md#the-status-of-a-script).
- A bundle that has been damaged on its way does not run. That says nothing about who made it: get it from somebody whom you trust, as any other program.
- A program built on Linux needs the same libraries of the system as the `neoc` that made it, such as glibc and `libstdc++`, in the same version or a later one. To be safe, build it with a `neoc` for the oldest
  system that it is for.

## Limits of `neoc build`

- It makes programs for the system that it runs on, and only on Linux and Windows. Elsewhere it says so. `neoc bundle` works everywhere.
- It copies the `neoc` that runs. Neither one that it has built itself nor one that was compressed or changed can build another.
- Tools that rewrite a program, such as `strip`, can take its scripts away. It then ends with an error, and never becomes a plain `neoc`.
- We have not tried to sign one.
