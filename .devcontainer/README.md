# The dev container

Everything to build, test and measure neoc. It is an ordinary [dev container](https://containers.dev), so whatever supports those can use it.
Needs Docker, and in a new clone or worktree first `git submodule update --init`.

**From your computer:** your agent or editor stays where it is, edits the files and uses Git there, and sends the commands in with the
[devcontainer tool](https://github.com/devcontainers/cli) (`npm install --global @devcontainers/cli`). This works in a clone and in a Git worktree:

```sh
devcontainer up --workspace-folder .                               # starts it, or finds the one that runs
devcontainer exec --workspace-folder . cargo test -p luau-vm --lib
```

Cargo builds into `/home/dev/target` in the container, so what you build on your computer stays apart.

**From inside:** open a clone in VS Code and choose "Reopen in Container", or "Use Dev Container" for a new session in the
[Agents window](https://code.visualstudio.com/docs/agents/run/dev-containers). VS Code brings itself, its agents and
[your Git sign-in](https://code.visualstudio.com/remote/advancedcontainers/sharing-git-credentials) along. In a Git worktree, Git does not work in
there, because the worktree's files point outside the container.

Each folder has a container of its own, which stays as it is until you remove it with Docker. After a change to the Dockerfile or `devcontainer.json`,
`devcontainer up --workspace-folder . --remove-existing-container` makes a new one.
