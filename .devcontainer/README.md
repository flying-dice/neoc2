# The dev container

Everything to build, test, measure, commit and push neoc, with Claude Code in it. Needs Docker. Take a clone per piece of work, each in a folder with
a name of its own, because the container is named after it. A second Git worktree does not work: its files point outside the container.

- **VS Code:** open the clone and choose "Reopen in Container", or "Use Dev Container" for a new session in the
  [Agents window](https://code.visualstudio.com/docs/agents/run/dev-containers).
- **A terminal:** `devcontainer up --workspace-folder .`, then `devcontainer exec --workspace-folder . claude`, with the
  [devcontainer tool](https://github.com/devcontainers/cli).
- **The Claude desktop app:** start the container as in a terminal, then add an SSH connection to `neoc2`. With a clone in the
  folder `neoc2`, this goes into `~/.ssh/config`:

  ```
  Host neoc2
    User dev
    ProxyCommand docker exec -i -u root neoc2 /usr/sbin/sshd -i
  ```

  Let your public key in, in a shell with `<`, such as Git Bash:

  ```sh
  docker exec -i -u dev neoc2 sh -c 'cat >> ~/.logins/authorized_keys' < ~/.ssh/id_ed25519.pub
  ```

## Sign in, once per computer

In the container:

```sh
claude          # then /login
glab auth login --hostname gitlab.beluga-sirius.ts.net
git config --global user.name "YOUR NAME" && git config --global user.email "YOUR EMAIL"
```

GitLab gets a [project access token](https://docs.gitlab.com/user/project/settings/project_access_tokens/) of neoc2, with the role Developer and the
scopes `api` and `write_repository`. The Docker volume `neoc-logins` keeps the sign-ins, for every neoc container on the computer. Any code that runs
there can read them, so do not use a token or key that opens more than neoc2.
