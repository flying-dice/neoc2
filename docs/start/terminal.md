---
title: Try the command line
description: Use neoc eval to run a calculation without saving a script.
editorial:
  status: ready
  kind: procedure
  section: Getting started
  audience: New users
  reviewer: luna
  chapter: 1
  order: 5
  spotlight: spotlight/getting-started.ts
  verified_with: NeoC2 v0.0.2 on Windows x64
prev:
  text: Choose your installation guide
  link: /start/
---

# Try the command line

The prompt is where you type a command. Press **Enter** after each command. When the prompt returns, you can type another one.

## To try a line of Luau

1. In PowerShell or your terminal, type `neoc --version`. If you don’t see a version number, [check your installation](../install.md).
2. Run this calculation.

   ```sh
   neoc eval "print(6 * 7)"
   ```

   The terminal displays `42`. The word `eval` tells neoc to run the code between the quotation marks. The asterisk multiplies the numbers.

   ![The result 42 appears below the eval command and above the next prompt.](./eval.png)

3. Change `7` to `8` and run the command again. You should see `48`.

**Note** Use `print` to display the answer. When you want to keep your instructions, save them in a script.

## Related Topics

- [Run your first script](./first-script.md)
- [Command options for eval](../command-line.md#try-code-and-run-tests)

[Chapter 1 · Getting started](./index.md)
