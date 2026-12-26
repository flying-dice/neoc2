---
name: local-barricade-review
description: Ask Barricade's models what Barricade would ask them, before you push, cheaper models first. Use before pushing to a merge request, if you have Claude or Codex. Also use it, with or without them, whenever a review found something again after a fix. It says how to end the back and forth.
---

# Local Barricade review

Each round with Barricade costs a pipeline. The same models can read the change here first, with the same prompts and rules, in about a minute.
`request.sh` gives them only the rules and the change. In CI they also explore the repository, its history, the threads and the web, so Barricade can
find more.

This is a suggestion. With only Claude or only Codex, use that one. With neither, only [the second round](#from-the-second-round-on) is for you.

## How

[request.sh](request.sh) prints what Barricade asks about the commits of your branch: first about defects, then about style. It needs `glab`, signed
in. Commit, ask these models both questions, and only then fix what is right, before you go to the next step:

1. **Cheaper ones first:** Claude Sonnet 5.6 at its usual effort, and GPT-6.3 Astra at low effort.
2. **Barricade's own:** the two models at the top of [.gitlab-ci.yml](../../../.gitlab-ci.yml), at the effort given there.

**Claude** is a subagent with that model and effort. Tell it to save what `request.sh functional` prints to a file outside the
repository, to read all of it and answer it, then to do the same with `request.sh style`, and to change nothing. Outside Claude Code, give both to
`claude -p --model MODEL --effort EFFORT --tools "" --output-format json`. Its answer has a `session_id`, for `--resume` from the second request on.

**Codex**, here for step 1:

```sh
bash .claude/skills/local-barricade-review/request.sh functional |
    codex exec --model gpt-6.3-astra --config model_reasoning_effort=low --sandbox read-only --ignore-user-config \
        --skip-git-repo-check --cd "$(mktemp -d)" -
```

It prints the ID of its session at the start, which is the `SESSION` here:

```sh
bash .claude/skills/local-barricade-review/request.sh style |
    codex exec resume --model gpt-6.3-astra --config model_reasoning_effort=low --ignore-user-config SESSION -
```

**Keep the sessions,** as Barricade does: after a fix, commit it and ask each model both questions again in its own session, with the same effort. For
Codex that is `codex exec resume` both times. On [!25](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/merge_requests/25) Astra at high
effort found four of the five fixes that Barricade required in one session, but only two when each round started a new one.

**Check each finding against the code before you fix it.** If one is wrong, leave the code as it is and say why: here in the session of
that model, on the merge request in the thread, which Barricade reads. If a reader of the code needs the reason too, write it there. If the
same wrong finding keeps coming, propose a rule for [BARRICADE.md](../../../BARRICADE.md) in a merge request of its own.

## From the second round on

When a review finds something again after you fixed what the one before had found, here or in Barricade, stop fixing remark by remark. Put the
findings of all rounds side by side, name the kind of mistake they share, and look for a design in which it cannot happen:

- **Remove** what keeps raising them: an option, a special case, a fallback that nobody needs.
- **Leave it to something established:** the compiler, a library or a tool, instead of a parser or a format of our own.
- **Make the wrong state impossible to write:** a type, instead of a check, an order or a comment.
- **Keep each fact in one place** and derive the rest from it.
- **Let it fail** where it goes wrong, instead of guarding every case after it.

A new design may need the [consult skill](../consult/SKILL.md). If remarks go on after it, show the owner the choice instead of starting another
round.

On !25, for example, a report linked to a benchmark's folder, and a remark asked for the file. Looking the file up then brought three rounds of
remarks on the lookup. Linking to the folder again, with the reason beside it, ended them.
