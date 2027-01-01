---
title: Use a variable
description: Store the name in one place and join it to the greeting.
editorial:
  status: ready
  kind: procedure
  section: Getting started
  audience: New users
  reviewer: luna
  chapter: 1
  order: 7
  spotlight: spotlight/getting-started.ts
  verified_with: NeoC2 v0.0.2 on Windows x64
---

# Use a variable

A variable gives a value a name. In the [first script](./first-script.md), the whole greeting is one piece of text. You can keep the person’s name separate and reuse the greeting.

## To store a name

1. Open **hello/main.luau** in your text editor. Replace the greeting with these two lines and save the file.

   ```luau
   local name = "Sam"
   print("Hello, " .. name .. "!")
   ```

   `local name` creates a variable. The two dots join pieces of text. Keep the space after the comma inside the quotation marks.

2. From the folder containing **hello**, run `neoc hello/main.luau`. The greeting reads `Hello, Sam!`.
3. Change only `"Sam"` to `"Jo"`. Save the file and run the same command again. You should see `Hello, Jo!`.

**Note** Writing `"name"` inside the second line prints the word *name*. Leave the quotation marks off the variable to use its value.

## Related Topics

- [Give the script a name when you run it](./input.md)
- [Run your first script](./first-script.md)

[Chapter 1 · Getting started](./index.md)
