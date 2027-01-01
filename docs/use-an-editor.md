---
title: Use an editor
description: See a type error before running the script.
editorial:
  status: existing
  kind: procedure
  section: Scripts and packages
  audience: Luau developers
  reviewer: luna
---

# Use an editor

## What you get

For a package with a native module, your editor completes functions and the methods of values, explains them, names their
parameters while you write a call, and reports a wrong name, argument or result before the script runs.

This comes from [`luau-lsp`](https://github.com/JohnnyMorganz/luau-lsp), a language server for Luau. It is tested with version 1.71.0 on Linux, driven
over its protocol as [these scenarios](../requirements/features/033-find-rust-functions-in-my-editor.feature) do. It is not tested in the extension of
a particular editor.

## Set it up

1. Install the package, which brings its types: `neoc install example/pears`, and then `require("@pears")`. Rust's standard library is
   [a package too](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std), with no release yet: install it as its repository says.

   `neoc install` writes the alias into `.luaurc`, or into `.config.luau` if the project has that. With both files in one folder, `require` fails.

   Write `require("@std")` in scripts that you edit there. For `neoc`, `require("std")` is the same module, but Luau's own tools only know names with an `@`.

2. Open the folder that has this file.
3. Set `luau-lsp.platform.type` to `standard`. In VS Code, that is `"luau-lsp.platform.type": "standard"` in `settings.json`.
4. Start scripts with `--!strict`, or set `"languageMode": "strict"` in `.luaurc`, or `languagemode = "strict"` in the table `luau` of `.config.luau`. Without it, even a wrong name can pass.

For the modules of Lute, what `lute setup --with-luaurc` writes is enough for the editor. It is not enough to run the script with `neoc`, which has no `@lute` itself and
follows the same aliases: they lead to files that only have the types, and whose functions do nothing. To run it, the project needs [the packages with Lute's
library](command-line.md#coming-from-a-neoc-with-lute-built-in). `neoc install` does not replace an alias `lute` that leads somewhere else, so take that out of `.luaurc` first.

## A mistake that it finds before the script runs

```luau
--!strict
local std = require("@std")
print(std.cmp.max(10, 9))
```

The editor reports that `std.cmp.max` takes texts. `neoc` only says so when it gets to that line. Use `math.max` for numbers.

## What the editor does not tell you

- **What scripts cannot have looks like a typing mistake.** The name is only not there. When the script runs, a native module only says "attempt to call a nil
  value". The reason is in the package's `native.md`, if `module-bindgen` has made it.
- **Borrowed results.** A script gets copies of numbers, texts and whatever else Rust can copy, and can loop over a container of Rust. It
  does not get an iterator, as of `map:keys()`, or a `&mut`.
- **Traits.** A value has only the methods that `native.md` offers, so a `Duration` has no `clone` or `cmp`, and `<` does not compare two.
  `neoc` gives no reason for these: `duration.clone` is `nil`. `==`
  passes the check, but is only `true` for one and the same value, not for two durations that are equally long.
- **Types with parameters.** A native module only has [objects of a type](publish-a-package.md#generate-one-from-a-crate) whose parameters all
  have their default. For `Bag<S = u8>` that is `Bag<u8>`, and not `Bag<u16>`.
- **Long types.** Completion can print the whole structure of a type, where the explanation has its short name.
