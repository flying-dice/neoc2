# Run Lute's library on a crate

Date: 2026-12-23

## Status

Proposed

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
- **These files only translate.** What a function does belongs in the crate, or in neoc if it needs the running VM. A function that differs only in its
  name is passed on as it is, without another one around it. What the bindgen learns to give in the shape of Lute goes from these files.
- **What needs the running VM**, such as `@lute/task` and `@lute/vm`, belongs to neoc and not to the crate.
- **`require` is Luau's own library for it**, which Lute uses too. So the rules for paths and aliases are the same. Where the files are and
  when two paths are one file is up to neoc, and differs as said below.
- **Lute's own tests measure it**, unchanged. A file that has passed must keep passing.

## Consequences

- Fixes in Lute's library come with a new version of the submodule.
- The bindgen decides what scripts get of the crate, and a test prints the connection from that. The test only knows what `lute` needs, and goes away
  once the bindgen prints bindings itself.
- An error of the native layer is a table with [a code](2026-12-23-take-the-code-of-an-error-from-its-kind.md), as everywhere in neoc. In Lute it is a
  text, so a project that looks for words in such an error needs a change.
- `@std` and `@lute` come before the aliases of a project, as in Lute, and so do `@rust` and `@neoc`, which Lute does not have. `@batteries` is only for
  the library itself, also as in Lute.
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
- On Windows, a script whose own path is not UTF-8 runs, but every `require` in it is an error that says so. Such a path has half of a pair in UTF-16. Luau's
  library passes paths on as bytes, and Rust can only make such a path from bytes that it made itself. On Linux and macOS any path works.
- Open: whether this stays built in, or becomes a [package](2026-12-23-install-modules-as-packages.md).
