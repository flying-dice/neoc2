---
title: Install neoc on macOS
description: Install the CLI on macOS and check that the terminal finds it.
editorial:
  status: ready
  kind: procedure
  section: Getting started
  audience: New users
  reviewer: luna
  chapter: 1
  order: 4
prev:
  text: Introducing neoc
  link: /start/introduction
next:
  text: Try the command line
  link: /start/terminal
---

# Install neoc on macOS

Use **Terminal** on a Mac with Apple silicon. Choose **About This Mac** from the Apple menu and check **Chip**. The download requires Apple silicon. You need `curl` and Bash to run the installer.

**Before you install** The installer replaces `neoc` in `$HOME/.neoc/bin` by default. To keep an existing copy, run `export NEOC_INSTALL_DIR="$HOME/neoc2-bin"` first, using a folder where you have no copy of neoc. Use that folder in place of `$HOME/.neoc/bin` in steps 2 and 3 and in your shell profile.

## To install neoc

1. Run the [NeoC2 installer](https://github.com/flying-dice/neoc2/blob/main/scripts/install.sh) from the project repository.

   ```sh
   (set -o pipefail; curl -fsSL https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.sh | bash)
   ```

2. Check the program in the default installation folder.

   ```sh
   "$HOME/.neoc/bin/neoc" --version
   ```

3. Add the folder to the search path in this terminal.

   ```sh
   export PATH="$HOME/.neoc/bin:$PATH"
   neoc --version
   ```

   The two version numbers should match. If only the full path works, check the folder name in the `export` command.

## To use neoc in new terminals

Add the `export` line from step 3 to your shell’s startup file, such as `~/.zshrc` for interactive Zsh. Open a new terminal and run `neoc --version` to check the setting.

## Related Topics

- [Try the command line](./terminal.md)
- [Install NeoCloud or select a release](../install.md#bash-on-linux-or-macos)

[Chapter 1 · Getting started](./index.md)
