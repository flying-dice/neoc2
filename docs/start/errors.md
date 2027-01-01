---
title: Correct an error
description: Read a file name and line number, then supply a missing argument.
editorial:
  status: ready
  kind: troubleshooter
  section: Getting started
  audience: New users
  reviewer: luna
  chapter: 1
  order: 9
  spotlight: spotlight/getting-started.ts
  verified_with: NeoC2 v0.0.2 on Windows x64
---

# Correct an error

If you see `Please supply a name`, the [greeting script](./input.md) has stopped on its second line. You can fix this by changing the command.

## To find the cause

1. From the folder containing **hello**, run the script without a name.

   ```sh
   neoc hello/main.luau
   ```

2. Look for `main.luau:2: Please supply a name` near the start of the message. The number after the file name is the line to inspect. The lines under `stacktrace` show how the program reached it.
3. Open **hello/main.luau** and find line 2. The call to `assert` checks whether you supplied a name. Leave the check in place.

## To run the script successfully

Add the name to the command.

```sh
neoc hello/main.luau Jo
```

You should see `Hello, Jo!` and the prompt. You can stop here.

![The error names line 2. Below the stack trace, the command ending in Jo succeeds.](./fixed.png)

**If you still see an error** Check the file name in the message. If it names a different file or the line contains different code, compare your saved file with the [complete example](./input.md).

## Related Topics

- [Review what you’ve learned](./summary.md)
- [Check an exit status](../command-line.md#status)

[Chapter 1 · Getting started](./index.md)
