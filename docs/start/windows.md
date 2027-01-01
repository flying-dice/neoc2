---
title: Install neoc on Windows
description: Install the CLI on Windows x64 and verify it in PowerShell.
editorial:
  status: ready
  kind: procedure
  section: Getting started
  audience: New users
  reviewer: luna
  chapter: 1
  order: 2
prev:
  text: Introducing neoc
  link: /start/introduction
next:
  text: Try the command line
  link: /start/terminal
---

# Install neoc on Windows

Use PowerShell on a Windows x64 computer. The installer downloads **neoc** and checks the release checksum. If you have an open copy of neoc, close it first.

**Before you install** The installer replaces `neoc.exe` in `$HOME\.neoc\bin` by default. To keep an existing copy, run `$env:NEOC_INSTALL_DIR = "$HOME\neoc2-bin"` first, using a folder where you have no copy of neoc. Use that folder in place of `$HOME\.neoc\bin` in steps 2 and 3 and in your user Path.

## To install neoc

1. Open **PowerShell**. Run the [NeoC2 installer](https://github.com/flying-dice/neoc2/blob/main/scripts/install.ps1) from the project repository.

   ```powershell
   irm https://raw.githubusercontent.com/flying-dice/neoc2/main/scripts/install.ps1 | iex
   ```

2. Check the program at its default location.

   ```powershell
   & "$HOME\.neoc\bin\neoc.exe" --version
   ```

3. Put that folder first on the search path for this PowerShell window.

   ```powershell
   $env:Path = "$HOME\.neoc\bin;$env:Path"
   neoc --version
   ```

   You should see the same version number as in step 2. Keep this window open for the next lesson.

## To use neoc in new windows

In **Edit environment variables for your account**, select **Path**, then **Edit**. Add `%USERPROFILE%\.neoc\bin` as a new entry. Confirm the changes and open a new PowerShell window to check `neoc --version`.

## Related Topics

- [Try the command line](./terminal.md)
- [Choose an installation folder or release](../install.md#upgrade-or-roll-back)

[Chapter 1 · Getting started](./index.md)
