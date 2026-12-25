# Refuse what a script was not allowed

Date: 2026-12-25

## Status

Proposed

## Context

[Issue #6](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/6) asks who decides what a script may reach. Scripts are about to get
files, network and programs, from Rust's standard library and from Lute's. Both have them in a few large modules, so a permission for each module, as
in the old neoc, would allow nearly everything at once.

[Six consultants](../.journal/2026-12-25-consult-permissions.md) were asked. None objects to refusing by default, and all
are against a question in the terminal.

## Decision

**What a permission covers**
- **An ability**, whichever module it comes through: `read`, `write`, `network`, `environment`, `programs`. `all` is everything.
- **It is not narrowed to a folder or a host yet.** `--allow=read=./data` stays free for that. It needs a check at each call that knows links, and
  both Deno and Node.js have had holes there.

**Who says what a function can reach**
- **Whoever gives functions to scripts marks each one** with the permissions that it needs, which can be none. The marks are a list by the names that
  scripts use, written by hand and apart from the generated bindings: the bindgen does not guess. None are needed by a function that reaches
  nothing, or that only tells what a script may always learn, as listed under Consequences.
- **A function without a mark needs `all`.** So what nobody has looked at is refused, and not let through.
- **Native code of a package needs `all`**, because it can do whatever the program can. A permission for single packages can come with the [package
  manager](2026-12-23-install-modules-as-packages.md).

**How it is given**
- **Refused unless allowed**, with `neoc --allow=read,network main.luau`.
- **No question in the terminal, and nothing remembered.** The error has the flag to add.
- **No file of a project gives a permission**, because it comes with the code that is not trusted. A package may later ask for some in its manifest,
  and the person confirms them on the command line.
- **`luau-vm` takes the permissions from its host**, for each VM. So the command line has one set, and NeoCloud can have one for each app.

**Where it is enforced**
- **When a VM hands out a function of a module.** A refused one is replaced by one that raises an error. So a module loads as always, and a call that
  is allowed costs nothing more. What a host gives to every script as a global has no permissions.
- **A permission holds for the whole VM**, and cannot be taken back while it runs. A VM that a script starts gets the same permissions or fewer.

## Consequences

- We call it consent, not a sandbox. `write` and `programs` are as good as `all`, and `read` gives the environment variables on Linux, through
  `/proc`. The [feature](../requirements/features/017-decide-what-a-script-may-reach.feature) tells this to whoever runs scripts.
- A wrong mark lets a script do too much, and nothing notices. Marks need a review as `unsafe` does. That includes what only looks harmless:
  `Path::exists` reads the disk, and an address can be looked up in the network.
- A function that can both read and write, by an argument, needs both. A crate that wants to ask for less has a function for each.
- What an allowed function returns, such as an open file, works without another question.
- `require` needs no permission. So a script can load any Luau file that the user can read, and see from an error whether a file is there.
- Without a permission a script also learns its arguments and process ID, the system and its processor, and the paths of `neoc`, the current folder, the home folder
  and the folder for temporary files.
- A project written for Lute runs with its files unchanged, but whoever runs it adds the permissions, or `--allow=all`.
- The bindgen for Rust's standard library ([issue #1](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/1)) need not change before
  `@rust/std` ships, but each of its functions needs a mark, or it is only there with `all`.
- To refuse more by default later would break scripts. To allow more would break none, but takes away what people count on, so it needs a decision too.
