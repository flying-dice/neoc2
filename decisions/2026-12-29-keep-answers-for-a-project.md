# Keep answers for a project

**Status:** Proposed

## Context

neoc asks for the same modules on every run ([#25](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues/25)). [Allow scripts modules by name](2026-12-25-allow-scripts-modules-by-name.md) left out what keeps an answer, because the first version of it took more code than the
permissions themselves: one file for all answers, which was locked, parsed and changed in place, and checks of every folder on the way to it. The
[panel](../.debates/2026-12-25-what-a-script-may-reach.md) had decided what an answer means. This is about how to keep it with less.

## Decision

- **"Always" keeps an answer for one module in one project.** A project is the nearest folder around the script, or the one it is in, with a `neoc.json`. `{}` in that is enough. Without one, the answer is for that script
  only: else one answer in `~/Downloads` would be for all that is ever saved there. The question shows which of the two it is.
- **The script decides which project it is, not the current folder.** Else `neoc ~/Downloads/pears.luau` would get what the project has in which somebody happens to be.
- **What a project lists under `allow` in its `neoc.json` is a request.** Once a script loads one of these modules, neoc asks for all of them in one question. neoc never writes that file.
- **A native module that is listed is still asked for by itself**, when it is loaded. Only then neoc knows where it is from, and the question must show that.
- **An answer for a native module is for its source.** All releases of a repository are one source. A package from anywhere else is a new source with each commit or checksum, because the folder that it is in says no more than that. This holds within a run too, also for `once`. `--allow` and `NEOC_ALLOW` are for the name, whatever the source.
- **A list that changes later brings nothing with it.** An answer is for the modules that the question showed, not for the file. So neoc asks for a module that is added, and refuses it without a terminal or with
  `--no-prompt`. What was accepted before still counts.
- **Each answer is one small file**, as [direnv](https://github.com/direnv/direnv/blob/master/internal/cmd/rc.go) does. Its name is a hash of the project, the module and the source. That it is there is the answer, and neoc never reads what is in it. So there are no locks, no
  changes in place, and nothing that can be damaged. The files of a project are in one folder, in the person's own configuration.
- **That folder counts only if it belongs to who runs neoc and nobody else can write to it.** Then nobody else can have made a file in it, whatever is around it. On Unix that is the owner and the mode, and on
  Windows the owner and the list of who may do what, where the system and its administrators count as the person, because they can do everything anyway. If others can write to it, or if neoc cannot tell, no answer
  counts and none is kept.
- **`neoc --forget FILE` takes all answers for the project of that script back.** It is a flag, because a command could be the name of a script.
- **Answers count without a terminal too**, and with `--no-prompt`. They are of the person who runs neoc, for this project. CI has none.

## Consequences

- An answer is for a path. Whatever is at that path later has it too: a new version of the project, or another project in its place. The question says so. Whoever puts another project there runs `neoc --forget` first. A project that is moved is asked about again, and so is one that is
  reached through another link.
- A script that works for its author because of an answer can fail in CI. Listing the module in `neoc.json` makes the refusal there say so. To see what a new user sees, run `neoc --forget`.
- Until now, `NEOC_ALLOW` and flags were all that counted without a terminal. With an answer, less is refused there than before, but never for anybody who has not given one.
- `neoc.json` was only read by `neoc install`. A mistake in it is now a warning whenever a script of the project runs, but never stops one, because a request allows nothing anyway.
- A module that is taken off the list stays allowed for whoever accepted it, until they use `--forget`.
- `--forget` needs a script that is still there. Answers for a script that was deleted stay in the person's configuration, and count again only if a script is put at the same path.
- A script with `@lute/fs` or `@lute/process` can write answers itself. This is consent, not a sandbox.
