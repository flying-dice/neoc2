# Working on neoc

## Test only what your change affects, and let Barricade see it first

1. **While you work, run only the tests that your change can affect**, and after a failure only what failed. Never `cargo test --workspace`: CI runs
   all tests on every merge request that changes more than text, so main stays protected without it. If no file changed since a run passed, do not
   run it again.
2. **When those pass, have Barricade clear the proposed change**, before you raise a merge request and before
   every later push. Answer or fix its findings, run the affected tests again, and repeat until it approves.
3. **Then push once.** Gather what is left to do into that push, since each one costs a whole pipeline. While reviews and pipelines run, go on with
   the next piece of work.

| You changed | Run |
|---|---|
| Only text: `*.md`, `decisions/`, `docs/`, `.journal/` | nothing |
| `crates/luau-vm`, `crates/luau-sys` | `cargo test -p luau-vm --lib MODULE`, and the scenarios of what changed |
| The same, in `unsafe` code or in what owns memory | also the Valgrind command of the job `test`, once and with `MODULE` at its end |
| `crates/lute`, `crates/lute-library` | `cargo test -p` that crate, and `cargo test -p neoc-cli --test NAME` for the test that uses it |
| What `crates/lute` or `crates/luau-vm` offers to bindings | also `cargo test -p module-bindgen --test committed` |
| `crates/neoc-cli` | `cargo test -p neoc-cli --bin neoc`, and `--test NAME` for the test that uses it |
| `crates/module-bindgen` | `cargo test -p module-bindgen --test reports`, and `--test committed`, and the scenarios of what changed |
| `crates/app-databases`, `crates/neoc-install`, `crates/neoc-packages`, `crates/neoc-module`, `crates/neocloud`, `crates/sqlx-module` | `cargo test -p` that crate |
| `crates/neoc-disk` | `cargo test -p neoc-disk`, and as for `crates/neoc-cli` |
| `crates/orchard`, `crates/orchard-native` | `cargo test -p orchard-native`, and `cargo test -p module-bindgen --test committed` |
| `crates/native-release`, `.github/workflows/native-packages.yml` | `cargo test -p native-release`, and `cargo test -p neoc-install --test generated_package` |
| `vendor/sqlx-postgres` | `cargo test -p sqlx-module`, and `cargo test -p neocloud` |
| A `.feature` file | its scenarios |
| `docs/neocloud-api.md`, whose examples are a test | the scenarios with `examples of the contract` in their name |

- **Scenarios by name:** `cargo test -p CRATE --test features -- --name 'PART OF THE NAME'`. `CRATE` is `app-databases`, `module-bindgen`, `neoc-install`, `neocloud` or `sqlx-module`
  for the features with that tag, and `neoc-cli` for all others.
  If you do not know what a change affects, run the tests of the crate, and no more.
- **Speed is checked only when a change asks for it.** Start the job `cost` when you think that the change may have slowed neoc: in how a call, an
  object, a string or the start of a script works, or in how neoc is built. It counts instructions, also on your machine with `bash bench/check.sh`.
  No merge request waits for it, and nobody starts it by habit. Start it right after the push, so that Barricade waits for the result.
- **Format and lint:** `cargo fmt`, and `cargo clippy -p CRATE --all-targets -- -D warnings`.
- **Keep the build files**, so that builds stay incremental: one clone per piece of work, and no `cargo clean` between runs. A full `target` takes
  over 6 GB. When less than 15 GB are free (`df -h .`), delete the clones and worktrees that you no longer need, then `debug/incremental` in the folder that
  cargo builds into, which is `/home/dev/target` in the dev container.

## Rules

- **What to build:** [requirements](requirements/). Only what is under "Now". Whatever changes what neoc does, or how it is
  used, goes into the [features](requirements/features/) first: also what a review, a consultation or a decision brings up. Not built yet: `@next`.
- **Established approaches first.** Do not solve a problem with a new pattern when one in the wild works well. Before a major change or any
  new pattern, ask the consultants with the [consult skill](.claude/skills/consult/SKILL.md).
- **Decisions** are in [decisions](decisions/), one file each. Do not work against an accepted one. Only the owner accepts a proposed one.
- **Small additions**, each tested, each showing what it costs.
- **Build, test and count instructions in the [dev container](.devcontainer/README.md):** start it as described there, then
  `devcontainer exec --workspace-folder . COMMAND`. Edit files and use Git on the computer itself, in a clone or worktree of your own. If neoc needs
  another tool, add it to the Dockerfile.
- **Prefer instruction counts to times:** `bash bench/check.sh` gives the same in every x86-64 dev container, however busy the computer is.
- **Do not report times from a shared computer.** CI does not time anything until benchmarks have a computer of their own. To find out why something
  is slow, use [the scripts in benchmarks](benchmarks/README.md) before you guess.
- **A benchmark does only the work it is named for:** no formatting, nothing else on the side, and only so little input that making it takes next to
  no time. Read [how to add one](benchmarks/README.md#add-a-benchmark) before you write or change one, and check it when you review one.
- **Clean code:** use `clean-code` to audit the staged diff before every commit and the full branch diff against `main` before every push,
  however small the change. Fix new findings above 0.5 and mark remaining ones at the affected lines with their scores. Report lower scores
  and summarize the audit in the merge request. No hook does this. Pass these requirements to any agent that commits.
- **In the pipeline, Barricade reviews last,** once all jobs that have started are over.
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
