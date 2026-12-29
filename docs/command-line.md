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
| 0 | All went well. |
| 1 | Something failed: the script cannot be read or raised an error, a permission was refused, an install failed, a server could not start. Also a wrong command line, such as an unknown option or a missing argument: stderr then says what is wrong, and shows the usage. |
| The script's own | The script ended the program with `exit`. |
| A signal | A signal ended the program, such as Ctrl-C (`SIGINT`), `SIGTERM`, or `SIGPIPE` when nobody reads what a script prints. |

On Unix, `neoc install` turns into the installer. So a signal reaches the one program that does the work.

## Arguments

- The flags of `neoc` come before the script. All that is behind the script is the script's, also `--help`, `--version` and `--`.
- As the first argument, a command wins over a file of the same name. `neoc install` installs packages, and `neoc ./install` runs the script `install`.
- In automation, call a script by `./name` or with its ending, such as `install.luau`. Neither can become a command.
- `-h`, `--help`, `-V` and `--version` work for `neoc`, `neoc install`, `neocloud`, `neocloud dev` and `neocloud serve`.

## Coming from the `neoc` before this one

Compared with [`flying-dice/nc/neoc`](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc) at `858580f9`.

| Before | Now |
|---|---|
| `neoc run FILE`, with flags behind `run` | `neoc FILE`, with flags before `FILE`. There is no `run`. |
| `neoc run --eval`, and running a folder or an archive | Not there. |
| `init`, `compile`, `build`, `bundle`, `github`, `module` | Not there. `install` is the only command. |
| A wrong command line: status 2 | Status 1, as for all else that fails, because pipelines for this `neoc` may count on it. |
| A word that is no command and no file: status 2 | Status 1. The message says that there is no such command. |
| `neoc.json`, searched from the current folder, allows what it lists | Searched from the script's folder. What it lists counts once you [accept it at a terminal](../requirements/features/017-decide-what-a-script-may-reach.feature). |
| Ctrl-C or `SIGTERM` ends `neoc` with status 130 or 143. A script could wait for it and clean up first. | The signal ends `neoc` at once. A shell still shows 130 or 143. |
| `neocloud`, alone or with only flags, means `neocloud serve` | It fails with status 1. Name the command. |
| `neocloud dev` takes several folders or none, and deploys again when a file changes | One `FOLDER`, loaded once. |
| Settings of the server are flags, and each has a variable | Only `--listen` is a flag. The rest are the variables `NEOCLOUD_DATABASE_URL` and `NEOCLOUD_API_TOKEN`. |
| `serve` without a database starts its own PostgreSQL | `serve` needs `NEOCLOUD_DATABASE_URL`. |
| `serve` without a token takes requests from anyone | `serve` needs `NEOCLOUD_API_TOKEN`. |
| Ctrl-C or `SIGTERM` lets `neocloud` answer the requests that run, then it ends | The signal ends `neocloud` at once. Those requests get no answer. |
| `neocloud` has `init`, `deploy`, `install`, `apps`, `logs`, `secret`, `rollback` | Not there. Deploy and roll back [through the API](../requirements/NEOCLOUD.md). |
