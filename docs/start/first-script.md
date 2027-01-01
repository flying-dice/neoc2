---
title: Run your first script
description: Create a Luau script with neoc, change its greeting and run it again.
editorial:
  status: ready
  kind: procedure
  section: Getting started
  audience: New users
  reviewer: luna
  chapter: 1
  order: 6
  prerequisites: [NeoC2 CLI, Text editor]
  spotlight: spotlight/first-script.ts
  verified_with: NeoC2 v0.0.2 on Windows x64
---

# Run your first script

Make a Luau script that greets you, then change the greeting and run it again. You need only the **neoc** program and a text editor.

## Before you begin

Open PowerShell on Windows or a terminal on macOS or Linux. Choose a folder where you can create files and where there is no folder named `hello`. Run `neoc --version`. This example uses NeoC2 v0.0.2.

If the command is missing, [install NeoC2](../install.md) and add its bin folder to your PATH. Open a new terminal and try again.

## To run your first script

1. Create the project.

   ```sh
   neoc init hello
   ```

   Look for `created main.luau`. The file is inside the new **hello** folder.

2. Stay in the same terminal folder and run the file.

   ```sh
   neoc hello/main.luau
   ```

   You should see `Hello from neoc` above the next prompt.

   ![The terminal shows the file name after the first command and the greeting after the second.](./first-script.png)

3. In your text editor, open **hello/main.luau**. Replace the line with the following and save the file.

   ```luau
   print("Hello, Sam!")
   ```

4. Return to the terminal and run the same command again.

   ```sh
   neoc hello/main.luau
   ```

   When you see `Hello, Sam!`, you know neoc ran your saved change. You can replace Sam with your own name.

## If something goes wrong

- **The command asks for `--kind`.** Check which executable your terminal runs. See [the installation instructions](../install.md) for the full path to the NeoC2 program. Put its folder first on your PATH and check the version again.
- **Nothing was written.** Setup leaves an existing file alone. Choose another empty working folder and start at step 1.
- **The file cannot be found.** If you moved into **hello**, run `neoc main.luau` there.
- **The greeting hasn't changed.** Check that you saved the same file you ran. Run step 4 again without repeating setup.

## Related Topics

- [Use a variable in the greeting](./variables.md)
- [Try a line of code and run tests](../command-line.md#try-code-and-run-tests)
- [Use an editor](../use-an-editor.md)

[Chapter 1 · Getting started](./index.md)
