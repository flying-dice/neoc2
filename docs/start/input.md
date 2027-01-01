---
title: Supply a name on the command line
description: Pass a name to a Luau script as an argument, including names with spaces.
editorial:
  status: ready
  kind: procedure
  section: Getting started
  audience: New users
  reviewer: luna
  chapter: 1
  order: 8
  spotlight: spotlight/getting-started.ts
  verified_with: NeoC2 v0.0.2 on Windows x64
---

# Supply a name on the command line

You can greet a different person each time you run the script. A value you type after the file name is called an *argument*.

## To pass a name to the script

1. Open the [greeting script](./first-script.md) in **hello/main.luau**. Replace its contents and save the file.

   ```luau
   local _, name = ...
   assert(name, "Please supply a name")
   print("Hello, " .. name .. "!")
   ```

   The three dots supply the script’s arguments. The first value is the script name. We use `_` to set it aside. The next value goes into `name`. The `assert` line stops the script with a message if the name is missing.

2. From the folder containing **hello**, run `neoc hello/main.luau Jo`. You should see `Hello, Jo!`.
3. To pass a name with a space, put quotation marks around it.

   ```sh
   neoc hello/main.luau "Sam Lee"
   ```

   You should see `Hello, Sam Lee!`. Without the quotation marks, the terminal sends two arguments and the script greets only Sam.

   ![The command encloses Sam Lee in quotes. The greeting displays both words together.](./input.png)

## Related Topics

- [Correct a missing name](./errors.md)
- [How neoc reads arguments](../command-line.md#arguments)

[Chapter 1 · Getting started](./index.md)
