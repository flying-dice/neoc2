# Working on neoc

- **What to build:** [requirements](requirements/). Only what is under "Now". Whatever changes what neoc does, or how it is
  used, goes into the [features](requirements/features/) first: also what a review, a consultation or a decision brings up. Not built yet: `@next`.
- **Established approaches first.** Do not solve a problem with a new pattern when one in the wild works well. Before a major change or any
  new pattern, ask the consultants with the [consult skill](.claude/skills/consult/SKILL.md).
- **Decisions** are in [decisions](decisions/), one file each. Do not work against an accepted one. Only the owner accepts a proposed one.
- **Small additions**, each tested, each showing what it costs.
- **Build, test and count instructions in the [dev container](.devcontainer/README.md):** start it as described there, then
  `devcontainer exec --workspace-folder . COMMAND`. Edit files and use Git on the computer itself, in a clone or worktree of your own. If neoc needs
  another tool, add it to the Dockerfile.
- **Before a push, run CI's checks** in the dev container: what the jobs `test` and `cost` in [.gitlab-ci.yml](.gitlab-ci.yml) run.
- **Prefer instruction counts to times:** `bash bench/check.sh` gives the same in every x86-64 dev container, however busy the computer is.
- **Do not report times from a shared computer.** CI does not time anything until benchmarks have a computer of their own. To find out why something
  is slow, use [the scripts in benchmarks](benchmarks/README.md) before you guess.
- **A benchmark does only the work it is named for:** no formatting, nothing else on the side, and only so little input that making it takes next to
  no time. Read [how to add one](benchmarks/README.md#add-a-benchmark) before you write or change one, and check it when you review one.
- **Clean code:** run the [clean-code skill](.claude/skills/clean-code/SKILL.md) before every commit and before every push, however small the
  change. No hook does it for you. When you hand work to an agent that commits, tell it to do the same.
- **Barricade reviews last,** once `test` and `cost` have passed. The [barricade skill](.claude/skills/barricade/SKILL.md) says how to
  act on its findings, and how to get a review before you push, which saves a pipeline on a larger change.
- **When a second review round finds something again,** do not fix remark by remark. Put the findings of all rounds side by side, name the kind of
  mistake they share, and look for a design that rules it out: remove what keeps raising them, leave it to the compiler or a library, make the wrong
  state impossible to write, keep each fact in one place, or let it fail where it goes wrong.
- **Learnings** go in `.journal/`, not in the requirements.
- **Everything goes in as a merge request** that Barricade has approved.
- **Every review thread gets an answer.** Fix what is right and worth it, and do not chase the rest. Answer in the thread what you changed, or
  why you did not. Leave it to Barricade to resolve its threads: it does so when the finding is fixed, or when it accepts your reason.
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
