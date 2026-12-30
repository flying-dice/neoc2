# Use an editor

## What you get

For `@rust/std` and for a package with a native module, your editor completes functions and the methods of values, explains them, names their
parameters while you write a call, and reports a wrong name, argument or result before the script runs.

This comes from [`luau-lsp`](https://github.com/JohnnyMorganz/luau-lsp), a language server for Luau. It is tested with version 1.71.0 on Linux, driven
over its protocol as [these scenarios](../requirements/features/033-find-rust-functions-in-my-editor.feature) do. It is not tested in the extension of
a particular editor.

## Set it up

1. Put the types into your project. A package with a native module brings its own: `neoc install example/pears`, and then `require("@pears")`.

   The package with the types of `@rust/std` is [not published yet](../requirements/MODULE-BINDGEN.md#the-luau-types). Until then, copy
   [`crates/rust-std/generated/std.luau`](../crates/rust-std/generated/std.luau) to `rust/std.luau` in your project, and have this in `.luaurc`:

   ```json
   { "aliases": { "rust": "./rust" } }
   ```

   If the project has a `.config.luau`, add the alias there instead. With both files in one folder, `require` fails:

   ```luau
   return { luau = { languagemode = "strict", aliases = { rust = "./rust" } } }
   ```

2. Open the folder that has this file.
3. Set `luau-lsp.platform.type` to `standard`. In VS Code, that is `"luau-lsp.platform.type": "standard"` in `settings.json`.
4. Start scripts with `--!strict`, or set `"languageMode": "strict"` in `.luaurc`, or `languagemode` as above. Without it, even a wrong name can pass.

For the modules of Lute, what `lute setup --with-luaurc` writes is enough for the editor. It is not enough to run the script with `neoc`, which has no `@lute` itself and
follows the same aliases: they lead to files that only have the types, and whose functions do nothing. To run it, the project needs [the packages with Lute's
library](command-line.md#coming-from-a-neoc-with-lute-built-in). `neoc install` does not replace an alias `lute` that leads somewhere else, so take that out of `.luaurc` first.

## A mistake that only the editor finds

```luau
--!strict
local std = require("@rust/std")
print(std.cmp.max(10, 9))
```

The editor reports that `std.cmp.max` takes texts. `neoc` runs the script without an error, compares "10" and "9" as texts, and prints `9`.
Use `math.max` for numbers.

## What the editor does not tell you

- **What scripts cannot have looks like a typing mistake.** The name is only not there. For `@rust/std`, `neoc` says why when the script runs, as in
  "keys is not available", and so does [the report](../crates/rust-std/generated/report.md). A native module only says "attempt to call a nil
  value". Its reason is in the package's `native.md`.
- **Borrowed results.** A script gets copies of numbers, texts and whatever else Rust can copy, and can loop over a container of `@rust/std`. It
  does not get an iterator, as of `map:keys()`, or a `&mut`.
- **Traits.** A value has only the methods that the report offers, so a `Duration` has no `clone` or `cmp`, and `<` does not compare two.
  `neoc` gives no reason for these: `duration.clone` is `nil`. `==`
  passes the check, but is only `true` for one and the same value, not for two durations that are equally long.
- **Types with parameters.** A native module only has [objects of a type](publish-a-package.md#generate-one-from-a-crate) whose parameters all
  have their default. For `Bag<S = u8>` that is `Bag<u8>`, and not `Bag<u16>`.
- **A value of `@rust/std` is offered all functions of its type,** such as `from_secs` on a `Duration`. Calling that with `:` is a mistake.
- **Long types.** Completion can print the whole structure of a type, where the explanation has its short name.
