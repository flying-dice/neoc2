---
title: The command line
description: Check commands, arguments, permissions, output and exit status.
editorial:
  status: existing
  kind: reference
  section: Commands and contracts
  audience: Developers and operators
  reviewer: luna
---

# The command line

What `neoc` and `neocloud` promise to people and CI. The features
[031](../requirements/features/031-rely-on-the-command-line.feature) and
[032](../requirements/features/032-rely-on-the-neocloud-command-line.feature) test it, and
[039](../requirements/features/039-try-code-and-run-tests.feature) tests `neoc eval` and `neoc test`.
[040](../requirements/features/040-hand-over-a-program.feature) covers bundles.

## Streams

- What you asked for goes to stdout: what a script prints, the help, the version, where a server is.
- Errors and warnings go to stderr. Only the warnings of `neoc install` about packages are part of its report, on stdout.
- Without a terminal nothing asks a question. A module that is not allowed is refused at once.

## Status

| Status | Meaning |
|---|---|
| 0 | All went well. For a script, [the last thing that ran](#the-status-of-a-script) decides that. |
| 1 | Something failed: the script cannot be read or ended with an error, a permission was refused, an install failed, a server could not start. Also a wrong command line, such as an unknown option or a missing argument: stderr then says what is wrong, and shows the usage. Only what is wrong with a name in `--allow` or `NEOC_ALLOW` comes without the usage. |
| The script's own | The script ended the program with `exit`. |
| A signal | A signal ended the program, such as Ctrl-C (`SIGINT`), `SIGTERM`, or `SIGPIPE` when nobody reads what a script prints. |

A message about a wrong command line leaves out the values of unknown options and all packages, because they can have passwords in them.

`neoc install` runs in the process of `neoc`, so a signal to that process ends the install. A `git` that it has started goes on, unless the
signal goes to the whole group, as with Ctrl-C.

As the first process of a container, `neoc` and `neocloud` do not end with `SIGINT` or `SIGTERM`, because Linux leaves these out for a program that does
not handle them. Start the container with an init, as in `docker run --init`.

### The status of a script

Only the last thing that ran decides, and not always. An error in a [task that has waited](../requirements/features/019-do-several-things-at-once.feature)
or in [another VM](../requirements/features/020-run-a-module-in-another-vm.feature) is on stderr, and the status can still be 0. If CI must fail then, catch the error
and end with a function that sets the status, such as `require("std").process.exit(1)` of [neoc-std](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std), which needs `--allow std-process`.
[`neoc eval` and `neoc test`](#try-code-and-run-tests) are stricter: any error that nothing catches gives status 1.

## Try code and run tests

Neither needs a project or a package, and neither gives scripts anything that `neoc FILE` does not.

```sh
neoc eval 'print(1 + 1)'
neoc test tests/price.luau tests/stock.luau
```

`neoc eval [FLAG...] [--] CODE [ARGUMENT...]` runs `CODE` as a script in the current folder, where `require` starts. Use `--` before code that begins with a dash, including a comment.

- It shows what the code prints, and not the value of an expression.
- The code gets `(eval)` and the arguments as `...`. Errors call it `(eval)` too, as in `./(eval):1: no pears`.
- The status is 0 if nothing failed, and 1 for any error that nothing catches, also in a task or in another VM. With `exit`, it is the code's own.
- Without code, or with nothing but spaces and comments, the status is 1.

`neoc test [FLAG...] FILE... [-- ARGUMENT...]` runs each file as a script of its own, in the order in which they are named. A test fails with an error, such as that of `assert`.

- Each file gets its name and the arguments behind `--` as `...`.
- For each file, stdout has a line `passed FILE` or `failed FILE` behind what the file prints, and at the end one such as `2 passed, 1 failed`. Letters that are not ASCII are escaped in these names. What went wrong is on stderr, with the file and the line.
- A file fails with any error that nothing catches, also in a task or in another VM. The other files still run.
- A file that cannot be read, or has no code in it, fails. One with code that checks nothing passes.
- A file that ends `neoc` with `exit`, whatever the status, fails. No file after it runs, and there is no last line.
- The status is 0 if all files passed, and else 1. If no file is named, it is 1 and nothing runs.
- Only files that are named run. `neoc` does not search folders, and leaves patterns such as `tests/*.luau` to the shell. PowerShell does not expand them: there, use `neoc test (Get-ChildItem tests/*.luau)`.
- Files share the process, but no globals and no modules of Luau. What a native module changes in the process, such as a variable of the environment, stays for the next file. The current folder does not.

Both take the flags `--allow`, `-A`, `--no-prompt` and `--no-native` behind the command and before `CODE` or the first `FILE`, and also `NEOC_ALLOW`.
[Permissions](#permissions) are those of any script. Each test file belongs to its own project. Code of `neoc eval` belongs to none, so neither a `neoc.json` nor an earlier answer `always` counts for it.

## Arguments

- The flags of `neoc` come before the script. All that is behind the script is the script's, also `--help`, `--version` and `--`.
- As the first argument, a command wins over a file of the same name. `neoc install` installs packages, and `neoc ./install` runs the script `install`. The same goes for `build`, `bundle`, `eval`, `init`, `package` and `test`.
- In automation, call a script by `./name` or with its ending, such as `install.luau`. Neither can become a command.
- `-h`, `--help`, `-V` and `--version` work for `neoc`, `neoc build`, `neoc bundle`, `neoc eval`, `neoc init`, `neoc install`, `neoc package`, `neoc test`, `neocloud`, `neocloud dev`, `neocloud init` and `neocloud serve`.
- The flags of `neoc bundle` and `neoc build` can come before or behind the script, because they run nothing.
- A bundle runs like a script, as `neoc shop.neoc ARGUMENT...`. All arguments of a program from `neoc build` are its script's. The first value of `...` is then the name that the program was started by.

## Start a project

| Command | What it writes | What to do then |
|---|---|---|
| `neoc init [FOLDER]` | `main.luau`, a script that needs no package | `neoc FOLDER/main.luau` |
| `neocloud init [FOLDER]` | `main.luau` and `neocloud.json`, an app that uses only `@neocloud/http` | `neocloud dev FOLDER`, and open the URL that it prints |

- Without `FOLDER`, both write into the current folder. A `FOLDER` that is missing is made, with those around it. An empty one, as from a variable that is not set, is an error.
- **Neither changes or deletes a file that is there.** If one of the names is taken, also by a folder or a link, nothing is written and the status is 1. So a second run leaves your edits as they are.
- Other files in the folder stay, and do not matter to `init`. But `neocloud dev` takes [all files of an app](../requirements/NEOCLOUD.md#apps-with-a-manifest) from there, so an empty folder is best.
- If writing fails halfway, such as on a full disk, the new files stay, and the message names them. Move them away before you try again.
- The app has the name of its folder. If that is [no name for an app](../requirements/features/032-rely-on-the-neocloud-command-line.feature), its English letters and digits make one: `My Shop` becomes `my-shop`.
  Without any, it is `app`. To change it, edit `app` in `neocloud.json`.

## Permissions

`--allow` and `NEOC_ALLOW` take the same names, with commas between them:

| Name | What it allows |
|---|---|
| `std-fs` | The native module of a package, by the name of its repository in lower case. In a folder that is not installed, it is the name of the folder. |
| `@neoc/stdio` | That `neoc` itself reads standard input for a script, as for `typeofModule("-")` of `@lute/luau`. It is not a module, and allows no package to read. |

What a script loads can be Luau that uses other packages, and then those need the permission: `std-fs` for `require("std").fs`, `lute-fs` for `@lute/fs`.
Neither of these two allows the other. No name allows all native packages of a library at once. `-A` allows everything.

Any other name with an `@`, such as `@lute/fs`, is an error in `--allow` and `NEOC_ALLOW`, and no script runs. In the `neoc.json` of a project it is a warning, and the rest of the list still counts.
[What a permission means](../requirements/features/017-decide-what-a-script-may-reach.feature) has more.

## Hand over a program

| Command | What it makes |
|---|---|
| `neoc bundle [FLAG]... FILE` | One file with the script and all that it needs, for another `neoc`. Without `--output` it is called like the script, with `.neoc` at the end. |
| `neoc build [FLAG]... FILE` | A program of them that runs without `neoc`. |
| `neoc bundle --show BUNDLE` | Nothing. It lists what is in a bundle. |

| Flag | Meaning |
|---|---|
| `--asset PATH` | Takes in a file with data, or a folder of them. Can be there several times. |
| `--include FILE` | Takes in a Luau file that no `require` names as a constant. Can be there several times. |
| `--root FOLDER` | The folder that all files are in |
| `--output FILE` | Where the result goes |
| `--force` | Replaces a file that is there |

The list of what got in is on stdout. If anything is missing or is a native module, the status is 1, stderr says all that is wrong, and no file is made. Neither form grants a permission.
[The guide](hand-over-a-program.md) has the rules and the limits.

## `neoc package`

For authors of packages. [The guide](publish-a-package.md#publish-from-the-command-line) shows how to use it, and the feature
[036](../requirements/features/036-publish-a-package.feature) tests it.

```text
neoc package check [--assets FOLDER] [PACKAGE]
neoc package build [--assets FOLDER] [PACKAGE] [-- CARGO_ARGUMENT...]
neoc package publish --output FOLDER [--assets FOLDER] [--github OWNER/REPOSITORY] [PACKAGE]
```

`PACKAGE` is the folder with `loom.config.luau`, and without it the current one. That file must have a `name` and a `version`.

| Command | What it does | Runs code of the package |
|---|---|---|
| `check` | Reads the package as `neoc install` will, and lists its files. Checks native modules that were built. Writes nothing. | No |
| `build` | Has `cargo build --release --locked` build the native module for this system. What is behind `--` is for cargo too. | Yes: its build scripts, and the library is loaded once to see what it needs of `neoc` |
| `publish` | Checks all of it, then writes `FOLDER/NAME-VERSION`. It needs a native module for every system in `loom.config.luau`. | No |

- **`build` needs Rust, which `neoc` does not have in it.** `--github` needs GitHub's program `gh`, with your account. Nothing else needs a program.
- **Only `--github` sends anything to others,** and always to github.com, whatever `NEOC_GITHUB_URL` and `GH_HOST` say. Without it, `publish` only writes files.
- `--assets` is where the native modules for all systems are, each with its record. Without it, that is `target/neoc-package` in the package.
- `--output` and `--assets` cannot be in the package, or they would become a part of it. In a package with a `Cargo.toml`, they can be in its `target`.
- A version that is there already is never replaced.
- Warnings are on stderr, and the status is still 0. A package that cannot be published is status 1.

## Run a script

Use `neoc [FLAG...] FILE [ARGUMENT...]`. Put flags before the script name. For example, `neoc --no-native main.luau` runs the script without native compilation. To run code without a file, use [`neoc eval`](#try-code-and-run-tests).

## Use the Rust standard library

Build and install [neoc-std](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std) in your project. Use `require("@std")` for editor support. The CLI also accepts `require("std")`.

Each native package needs its own [permission](#permissions). For example, run `neoc --allow std-fs main.luau` for a script that uses `std.fs`. Even a module that only calculates, such as `std.primitive`, needs permission for its package (`std-primitive`).

Run `neoc --no-prompt main.luau` to check access without an interactive prompt. A refusal names the package. Listing a package in `neoc.json` declares the request. You decide whether to grant it.

## Use Lute modules

Build and install [neoc-lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-lute) in the project. A script that loads `require("@lute/fs")` needs `--allow lute-fs`. To read standard input with `typeofModule("-")` from `@lute/luau`, use `--allow lute-luau,@neoc/stdio`.

### Choose aliases

Rust's `std` is not the `@std` of Lute, which [neoc-lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-lute) can install too.
`@lute/fs` and the rest of `@lute` work next to Rust's `std`. But the alias `std` can only lead to one of the two libraries:

| The project has | `require("std")` and `require("@std")` | `require("@rust/std")` |
|---|---|---|
| `neoc-std` | Rust's | Not there |
| `neoc-std` and `rust-std` | Rust's | Rust's |
| `rust-std`, and Lute's `@std` | Lute's | Rust's |

In the last case, `rust-std` brings `neoc-std` for itself, and the project gets no alias for that.

## Run a NeoCloud app

- [Create an app](#start-a-project) with `neocloud init FOLDER`.
- Run `neocloud dev FOLDER` for one local app. Open the URL it prints. When you save a change, [NeoCloud reloads the app](../requirements/features/038-see-each-change-of-an-app-at-once.feature). Refresh the browser to see the response.
- Run `neocloud serve` to host apps. Set `NEOCLOUD_DATABASE_URL` and `NEOCLOUD_API_TOKEN` first. Use `--listen` to choose the address. [Manage deployments through the operator API](neocloud-parity.md).

Apps without a manifest can use the server's bundled Lute modules. Availability of `@std` depends on the [server build](../crates/neocloud/BUNDLE.md). See [app modules and limits](../requirements/NEOCLOUD.md#apps-with-a-manifest) for apps with a manifest.
