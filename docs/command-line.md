# The command line

What `neoc` and `neocloud` promise to people and CI. The features
[031](../requirements/features/031-rely-on-the-command-line.feature) and
[032](../requirements/features/032-rely-on-the-neocloud-command-line.feature) test it.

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

On Unix, `neoc install` turns into the installer, so a signal to that process ends the installer. A `git` that it has started goes on, unless the
signal goes to the whole group, as with Ctrl-C.

As the first process of a container, `neoc` and `neocloud` do not end with `SIGINT` or `SIGTERM`, because Linux leaves these out for a program that does
not handle them. Start the container with an init, as in `docker run --init`.

### The status of a script

Only the last thing that ran decides, and not always. An error in a [task that has waited](../requirements/features/019-do-several-things-at-once.feature)
or in [another VM](../requirements/features/020-run-a-module-in-another-vm.feature) is on stderr, and the status can still be 0. If CI must fail then, catch the error
and end with `require("@rust/std").process.exit(1)`, which needs `--allow @rust/std/process`.

## Arguments

- The flags of `neoc` come before the script. All that is behind the script is the script's, also `--help`, `--version` and `--`.
- As the first argument, a command wins over a file of the same name. `neoc install` installs packages, and `neoc ./install` runs the script `install`.
- In automation, call a script by `./name` or with its ending, such as `install.luau`. Neither can become a command.
- `-h`, `--help`, `-V` and `--version` work for `neoc`, `neoc install`, `neocloud`, `neocloud dev` and `neocloud serve`.

## Permissions

`--allow` and `NEOC_ALLOW` take the same names, with commas between them:

| Name | What it allows |
|---|---|
| `@rust/std/fs` | That module of Rust's standard library, which is built in. `@rust/std` allows all of them. |
| `lute-fs` | The native module of a package, by the name of its repository in lower case. In a folder that is not installed, it is the name of the folder. |

`@lute/fs` is no name to allow. It is Luau in an installed package, and the native package that it uses needs the permission: `lute-fs` for `@lute/fs`, `lute-net` for
`@lute/net`. `lute-fs` does not allow `@rust/std/fs`, nor the other way around.

Any other name with an `@` is an error in `--allow` and `NEOC_ALLOW`, and no script runs. In the `neoc.json` of a project it is a warning, and the rest of the list still counts.
[What a permission means](../requirements/features/017-decide-what-a-script-may-reach.feature) has more.

## Coming from a `neoc` with Lute built in

Up to commit `02c17f8f` of this repository, Lute's library was a part of `neoc`. Now it is in packages of
[neoc-lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-lute). These have no release yet: build and install them locally, as that repository says.

| Before | Now |
|---|---|
| `require("@lute/fs")` works in every script | It works in a project that has the packages installed. In any other, `@lute` is not a valid alias. |
| `--allow @lute/fs`, also in `NEOC_ALLOW` | `--allow lute-fs`. The old name is an error with status 1. |
| `{ "allow": ["@lute/fs"] }` in `neoc.json` | `{ "allow": ["lute-fs"] }`. The old name is a warning, and allows nothing. |
| `@lute/task`, `@lute/time`, `@lute/crypto` and `@lute/vm` need no permission | They need one too: `lute-task`, `lute-time`, `lute-crypto` and `lute-vm`. |
| `typeofModule("-")` of `@lute/luau` reads standard input with `--allow @lute/luau,@lute/io` | It needs `--allow lute-luau,@rust/std/io`. |
| `@std/json` and the rest of Lute's `@std` are built in | `neoc` has no `@std`. A package can use that name for its own files. |
| `neocloud` gives apps a part of `@lute` and `@std` | The same part of `@lute`, for which apps need no package. `@std` is only in a `neocloud` that was [built with it](../crates/neocloud/BUNDLE.md). |
| `@rust/std` is built in, and allowed as `@rust/std/fs` | The same. |

## Coming from the `neoc` before this repository

Compared with [`flying-dice/nc/neoc`](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc) at `858580f9`.

| Before | Now |
|---|---|
| `neoc run FILE`, with flags behind `run` | `neoc FILE`, with flags before `FILE`. There is no `run`. |
| `neoc run --eval`, and running a folder or an archive | Not there. |
| `init`, `compile`, `build`, `bundle`, `github`, `module` | Not there. `install` is the only command. |
| A wrong command line: status 2 | Status 1, as for all else that fails, because pipelines for this `neoc` may count on it. |
| A word that is no command and no file: status 2 | Status 1. The message says that there is no such command. |
| `neoc.json`, searched from the current folder, allows what it lists | Searched from the script's folder. What it lists counts once you [accept it at a terminal](../requirements/features/017-decide-what-a-script-may-reach.feature). |
| Ctrl-C or `SIGTERM` ends `neoc` with status 130 or 143. A script could wait for it and clean up first. | The signal ends `neoc` at once, but for [the first process of a container](#status). A shell still shows 130 or 143. |
| `neocloud`, alone or with only settings such as `--listen`, means `neocloud serve` | It fails with status 1. Name the command. |
| `neocloud dev` takes several folders or none, and deploys again when a file changes | One `FOLDER`, loaded once. |
| Settings of the server are flags, and each has a variable | Only `--listen` is a flag. The rest are the variables `NEOCLOUD_DATABASE_URL` and `NEOCLOUD_API_TOKEN`. |
| `serve` without a database starts its own PostgreSQL | `serve` needs `NEOCLOUD_DATABASE_URL`. |
| `serve` without a token takes requests from anyone | `serve` needs `NEOCLOUD_API_TOKEN`. |
| Ctrl-C or `SIGTERM` lets `neocloud` answer the requests that run, then it ends | The signal ends `neocloud` at once, but for [the first process of a container](#status). Those requests get no answer. |
| `neocloud` has `init`, `deploy`, `install`, `apps`, `logs`, `secret`, `rollback` | Not there. Deploy and roll back [through the API](../requirements/NEOCLOUD.md). |
