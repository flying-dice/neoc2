# Run Lute's library on a crate

Date: 2026-12-23

## Status

Accepted

## Context

Projects written for [Lute](https://github.com/luau-lang/lute) should run with `neoc` unchanged. Lute's library has two layers. `@std` and `@batteries`
are Luau. Below them, `@lute` is C++ on libuv, tied to Lute's own runtime and to an older Luau.

We tried to link that C++. It works with a newer Lute only, brings a second runtime beside `luau-vm`, and makes the program five times as large.

## Decision

- **Lute's Luau is taken as it is**, from a submodule at version 1.0.0, and built into `neoc`.
- **The native layer is a Rust crate, `lute`**, which is a crate like any other for the [bindgen](../requirements/MODULE-BINDGEN.md). It has no `unsafe`, and knows
  nothing of Luau. Nothing in the bindgen may exist for its sake.
- **A small Luau file for each `@lute` module** gives the crate's functions the shape that Lute has: tables of options, values, functions with other
  names.
- **An error of `@lute` is a text, as in Lute**, with the same words and in the same place, so that a script which looks for words in one runs unchanged. The
  crate raises a table with [a code](2026-12-23-take-the-code-of-an-error-from-its-kind.md) like any other, and these files make a text of it. This was
  otherwise until 2026-12-26, when the owner decided that being compatible with Lute comes before every other decision.
- **These files only translate.** What a function does belongs in the crate, or in neoc if it needs the running VM. A function that differs only in its
  name is passed on as it is, with nothing around it but what makes a text of its errors. What the bindgen learns to give in the shape of Lute goes from these files.
- **What needs the running VM**, such as `@lute/task` and `@lute/vm`, belongs to neoc and not to the crate.
- **`require` is Luau's own library for it**, which Lute uses too. So the rules for paths and aliases are the same. Where the files are and
  when two paths are one file is up to neoc, and differs as said below.
- **Lute's own tests measure it**, unchanged. A file that has passed must keep passing.

## Consequences

- Fixes in Lute's library come with a new version of the submodule.
- The bindgen decides what scripts get of the crate, and prints the bindings, as for any other crate.
- `@rust/lute`, the crate itself, still has errors with a code, which Lute does not have.
- `@std` and `@lute` come before the aliases of a project, as in Lute, and so do `@rust` and `@neoc`, which Lute does not have. `@batteries` is only for
  the library itself, also as in Lute. neoc has one more name that is only for the library, `@internal`, for what several of the small files share.
- `luau-vm` still opens no files, and takes no path apart as a text. But it now knows Luau's rules for modules, such as `init.luau` and `.luaurc`. That
  is an exception from [the VM knows nothing of files](2026-12-23-keep-the-vm-apart-from-its-hosts.md), because every host would need the same rules. What a path means on this system, such as drives,
  links, the home folder, and upper and lower case, is up to the host, which leaves it to Rust's `std::path` and the disk.
- Paths with one real path, as the system gives it, are one module: through a link, in another case on Windows or macOS, or with another way to write
  a drive. Lute compares the texts of paths, and so loads such a file twice. As in Lute, a module behind a link finds the files next to the link. If it is
  loaded by two links, the first one counts. A file with two real paths stays two modules: a hard link, a server with two names, or a name in another
  case on a disk that Linux has mounted.
- The crate has no generated types yet. They come with the bindgen.
- Lute changes. Another version is a change of its own, with the tests of that version.
- A function or value that is not built yet is `nil` in its `@lute` module, not an error with a reason as in modules from the bindgen, because Lute's
  library reads some names it may never use. A whole `@lute` module that is not built cannot be loaded, and neither can what loads it, such as
  a part of `@std`. Functions of `@std` are there even if they cannot work yet, because that is Lute's own code. So a script that needs to know whether
  something is built checks for `nil` in the `@lute` module, not in `@std`.
- Open: whether this stays built in, or becomes a [package](2026-12-23-install-modules-as-packages.md).
