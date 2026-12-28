# Allow scripts modules by name

Date: 2026-12-25

## Status

Accepted by the owner on 2026-12-26: "The decision looks ok to me". A [panel of experts](../.debates/2026-12-25-what-a-script-may-reach.md) had settled it before, at the
owner's request. The owner had also decided to leave out for now what keeps an answer for later runs.

## Context

[Issue #6](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/6) asks who decides what a script may reach. The first answer, merged on
the same day, was an ability for each function, as in `--allow=read`. The owner then asked to settle open designs as the first neoc does, and later by
a debate that also looks at other projects. The first neoc allows
[whole modules](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neoc/requirements/decisions/002-deny-modules-by-default.md),
and has [ruled out](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc/-/blob/main/crates/neoc/requirements/decisions/031-a-grant-trusts-everything-the-module-can-do.md)
anything finer.

## Decision

**Which modules**
- **Refused unless allowed, by the name of the module**: `neoc --allow @lute/fs main.luau`. It trusts the script with all that the module can do.
- **`-A` allows everything.** `NEOC_ALLOW` takes the same names as `--allow`, also for each `neoc` that a script starts.
- **Lute's `@std` and your own Luau files need no permission**, but what they load of `@lute` does.
- **`@lute/task` needs none**, unlike in the first neoc: it only waits, and runs functions that the script has.
- **Each module of Rust's standard library is one to allow**, as `@rust/std/fs`, because `@rust/std` as a whole would be close to `-A`.
  `--allow @rust/std` does that for whoever wants it. What is further inside, such as `@rust/std/os/unix`, comes with `@rust/std/os`. Those that only calculate, such as `@rust/std/str`, need none. They are on a short list, and
  what is not on it is refused.
- **A native module is allowed by its name**, which has no `@`, and which is tied to where it comes from: two sources with one name are an error.
- **What `@lute` is made of has the same permission.** A script that loads `@rust/lute` itself needs `@lute/fs` for the `fs` in it, and
  `@lute/process` for `@neoc/program`. To hide these from scripts by who calls `require` fails: a function of `@std` calls it for a script.

**Who says so**
- **At a terminal, neoc asks for any other module**: no, or once, which is for the whole run.
- **Without a terminal, or with `--no-prompt`, neoc refuses** what nobody has allowed. CI uses `--allow` or `NEOC_ALLOW`.
- **neoc keeps no answers yet**, so there is no "always". It also does not read what a project lists under `allow` in its `neoc.json`: that is only a
  request, and neoc would have to remember who accepted it. The panel had decided for both, and they were built. But to keep the answers in a file that
  nobody else can change, on every system, took more code than the permissions themselves. They come back as a change of their own.
- **What an installed package lists grants nothing**, because a permission is for the whole run. `neoc install` prints it (still to
  come).

**Where it is enforced**
- **In `luau-vm`, when a script loads a module**, or reads one that is inside `@rust/std`. Calls cost nothing more. The host decides, for each VM.

## Consequences

- There is no list of functions to keep right, only the short one of modules that reach nothing. A new module of Lute or of Rust needs a permission
  from the start. For a new function in one that needs none, a test fails until somebody has looked at it.
- This is consent, not a sandbox. `@lute/fs` cannot be allowed for reading only, and whoever can write files can change one that runs later.
- Lute's `@std/path` needs `@lute/system` and `@lute/process`, and with that one a script will be able to start any program, once that is built. From
  then on, to join two paths takes a permission that is as good as `-A`.
- Whoever runs a script often types its permissions each time, or puts them into a script of the shell or into `NEOC_ALLOW`.
- An answer at the terminal can be tricked out of people, as [Deno](https://github.com/advisories/GHSA-mc52-jpm2-cqh6) has seen. neoc
  resets how text looks, ignores what was typed before the question, and shows characters that a terminal obeys as codes. It
  does not ask if the output of the script goes through a pipe, because that could come after the question. It also
  does not ask while the script reads what is typed, or once the script has started a program that can: that one, or another that it has started, could get the answer. But a script can still print
  something misleading before it.
- Still to come: what packages list, and answers that neoc keeps, with the list of a project.
