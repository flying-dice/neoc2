---
name: barricade
description: Get a code change reviewed by Barricade, a service in which Claude and Codex review independently. Use when a change is ready, before you open or update a merge request or report the work as done, when the user asks for a review by Barricade or a second opinion on local changes or a GitLab merge request, and to answer or follow up on Barricade's findings.
---

# Barricade

Barricade reviews what you changed with Claude and Codex, in the project's own devcontainer. It works for changes that are not committed or pushed yet, and for projects that are not on GitLab yet. You only need `git` and `curl`, and to be on the tailnet.

Send changes only if your user is fine with this service seeing the code. Asking you to use Barricade settles that.

## Review local changes

1. Look at `git status`. New files are sent too, unless git ignores them, so make sure that nothing lies around that should not leave the machine, such as credentials.

   If `origin` is not on the GitLab that Barricade uses, the repo's **whole history up to your commit** goes along, because Barricade cannot fetch it. Make sure that your user is fine with that too.

2. Run this inside the repo. On Windows, use Git Bash.

   ```sh
   curl -fsS https://barricade.beluga-sirius.ts.net/submit.sh | sh -s -- "What the change is for, and what to look at"
   ```

   It sends everything since the branch left the main one, leaves your repo as it is, and prints the review's id.

3. Get the outcome. A review takes a few minutes; repeat this until it no longer says that the review is queued or running.

   ```sh
   curl -fsS "https://barricade.beluga-sirius.ts.net/v1/reviews/<id>/report?wait=100"
   ```

If you have Barricade's MCP tools, `get_review` does the same as step 3.

If Barricade answers 401, it needs a token. Ask your user to set `BARRICADE_API_TOKEN` in your shell. The script in step 2 uses it by itself; to every other `curl` here, add `-H "Authorization: Bearer $BARRICADE_API_TOKEN"`.

## Review a merge request

This reviews what was last pushed to it:

```sh
curl -fsS https://barricade.beluga-sirius.ts.net/v1/reviews -d '{"source": {"type": "gitlab_mr", "project": "group/project", "iid": 7}, "instructions": "..."}'
```

The answer starts with the `id` for step 3. With `"publish": true` the outcome is also posted on the merge request, and Barricade approves it or withdraws its approval. Others see that, so only do it if your user wants it. If the project's pipeline has a `barricade` job, pushing is enough: that job does all this, once the other jobs have passed.

## Act on the outcome

- **Changes requested:** check each finding against the code yourself. Fix those that are right and worth it. Do not chase the rest: one that is wrong, redundant, too unlikely to matter or not part of this change needs a reason, not a fix.
- **Approved:** what is still listed is advice. Take it where it is worth it.
- **Incomplete:** a reviewer did not finish. This is no approval, so ask again. If it says that an agent is not logged in, tell your user: they sign it in under Settings on <https://barricade.beluga-sirius.ts.net>.
- **The reviewers could not run the tests:** the project has no devcontainer, or one without its tools. Offer your user to add a `.devcontainer/devcontainer.json` that has them and installs the dependencies in its `postCreateCommand`. Until then, give one with each review: `submit.sh` takes it as its second argument, as a file or as JSON such as `'{"image": "node:24", "postCreateCommand": "npm ci"}'`, and `/v1/reviews` as `devcontainer`.
- **A finding suggests a redesign:** weigh it first, as it can make other findings go away. Patching those one by one would be wasted.
- **The rounds go in circles:** stop patching. Follow the redesign if a finding suggests one. If none does, if you followed one already, or if it changes what the work is about, ask your user how to go on.

Then ask for the next round in the same way, from the same branch, and answer every open finding by its id:

```sh
curl -fsS https://barricade.beluga-sirius.ts.net/submit.sh | sh -s -- "F1: fixed. F2: on purpose, because the caller already checks it. F3: moved to issue 12."
```

The reviewers remember the earlier rounds and check each open finding again. A merge request opened from the branch continues them. If they accept your reason, they withdraw the finding, even if it is true.

On a merge request, give the reason as a reply in the finding's thread. **Do not resolve the thread yourself:** Barricade does that when it accepts the reason, and opens it again if you did it without one that it accepts. Then push, or run the pipeline's `barricade` job again if no code has changed. If it does not accept a reason, fix the finding or ask your user. Do not repeat the same answer. If the review was not posted there, there are no threads: give the reasons in the `instructions` of the next one.

Tell your user the verdict, what you fixed, and what you left and why. Never call a change reviewed if the last round was not of its current state.
