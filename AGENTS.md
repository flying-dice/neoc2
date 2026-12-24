# Working on neoc

- **What to build:** [requirements](requirements/). Only what is under "Now". Whatever changes what neoc does, or how it is
  used, goes into the [features](requirements/features/) first: also what a review, a consultation or a decision brings up. Not built yet: `@next`.
- **Established approaches first.** Do not solve a problem with a new pattern when one in the wild works well. Before a major change or any
  new pattern, ask the consultants with the [consult skill](.claude/skills/consult/SKILL.md).
- **Decisions** are in [decisions](decisions/), one file each. Do not work against an accepted one. Only the owner accepts a proposed one.
- **Small additions**, each tested, each showing what it costs.
- **Work in the [dev container](.devcontainer/):** build, test, commit and push there, in a clone of your own. If neoc needs another tool, add
  it to the Dockerfile.
- **Prefer instruction counts to times:** `bash bench/check.sh` gives the same in every x86-64 dev container, however busy the computer is.
- **Report times only from the [bench server](bench/server/run.sh):** `bash bench/server/run.sh COMMIT 'COMMAND'` runs it on that pushed commit, in a
  container from the Dockerfile on `main`, on cores that nothing else uses: first on one, then on two. Report both. It signs in to the server as
  root, so it is started from a checkout of `main`, never from the branch it measures. From the container, give your coordinator the commit and the
  command. Alternate the runs of what you compare, and compare medians.
- **Clean code:** run the [clean-code skill](.claude/skills/clean-code/SKILL.md) before every commit and before every push, however small the
  change. No hook does it for you. When you hand work to an agent that commits, tell it to do the same.
- **Learnings** go in `.journal/`, not in the requirements.
- **Everything goes in as a merge request** that Barricade has approved.
- **Review threads get closed.** Fix what a reviewer found, small remarks too, or leave it for a reason. Answer in the thread what you changed,
  or why you did not, and resolve it. A merge request with an open thread is not done.
- **Comments in GitLab say where they come from**, because all sessions write as the owner. Start each one on a merge request or ticket with this
  header and an empty line. Leave out what you do not have.

  ```markdown
  > **From:** TOOL session [TITLE](LINK) (`SHORT ID`) · MODEL\
  > **Host:** COMPUTER, local session\
  > **Workstream:** WHAT YOU WORK ON, `BRANCH`, !MR
  ```

  `LINK` opens the session, and `SHORT ID` is the start of its ID:

  | `TOOL` | `LINK` | `SHORT ID` |
  |---|---|---|
  | Claude Code | `claude://claude.ai/epitaxy/local_1a2b3c4d-…`, from the desktop app's tool `get_session` with `self` | `local_1a2b3c4d` |
  | Codex | `codex://threads/1a2b3c4d-…`, with the ID of the thread | `1a2b3c4d` |
