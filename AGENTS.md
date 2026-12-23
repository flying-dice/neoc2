# Working on neoc

- **What to build:** [requirements](requirements/). Only what is under "Now". Whatever changes what neoc does, or how it is
  used, goes into the [features](requirements/features/) first: also what a review, a consultation or a decision brings up. Not built yet: `@next`.
- **Established approaches first.** Do not solve a problem with a new pattern when one in the wild works well. Before a major change or any
  new pattern, ask the consultants with the [consult skill](.claude/skills/consult/SKILL.md).
- **Decisions** are in [decisions](decisions/), one file each. Do not work against an accepted one. Only the owner accepts a proposed one.
- **Small additions**, each tested, each showing what it costs.
- **Work in the [dev container](.devcontainer/):** build, test, commit and push there, in a clone of your own. If neoc needs another tool, add
  it to the Dockerfile.
- **Prefer instruction counts to times:** `bash bench/check.sh` gives the same in every x86-64 container, however busy the computer is.
- **Report times only from an [isolate](bench/isolate/run.sh):** `bash bench/isolate/run.sh 'COMMAND'` runs it in the same container, in a new
  VM that is destroyed afterwards. It starts on the computer itself, so from the container, push and give your coordinator the commit and the
  command. The VM does not keep out what else the computer does: alternate the runs of what you compare, and compare medians.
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
