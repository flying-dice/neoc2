# Working on neoc

- **What to build:** [requirements](requirements/). Only what is under "Now". Whatever changes what neoc does, or how it is
  used, goes into the [features](requirements/features/) first: also what a review, a consultation or a decision brings up. Not built yet: `@next`.
- **Established approaches first.** Do not solve a problem with a new pattern when one in the wild works well. Before a major change or any
  new pattern, ask the consultants with the [consult skill](.claude/skills/consult/SKILL.md).
- **Decisions** are in [decisions](decisions/), one file each. Do not work against an accepted one. Only the owner accepts a proposed one.
- **Small additions**, each tested, each showing what it costs.
- **Clean code:** run the [clean-code skill](.claude/skills/clean-code/SKILL.md) before every commit and before every push, however small the
  change. No hook does it for you. When you hand work to an agent that commits, tell it to do the same.
- **Learnings** go in `.journal/`, not in the requirements.
- **Everything goes in as a merge request** that Barricade has approved.
- **Comments in GitLab say where they come from**, because all sessions write as the owner. Start each one on a merge request or ticket with this
  header and an empty line. Leave out what you do not have.

  ```markdown
  > **From:** Claude Code session [TITLE](LINK) (`SHORT ID`) · MODEL\
  > **Host:** COMPUTER, local session\
  > **Workstream:** WHAT YOU WORK ON, `BRANCH`, !MR
  ```

  `LINK` opens the session. In the Claude desktop app, the tool `get_session` with `self` gives title and link, such as
  `claude://claude.ai/epitaxy/local_1a2b3c4d-…`, and the short ID is `local_1a2b3c4d`. In Codex it is `codex://threads/` with the ID of the thread.
