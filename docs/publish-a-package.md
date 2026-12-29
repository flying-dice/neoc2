# Publish a package

## Files

A package is a public repository on GitHub with files of Luau. One that is not for everybody can be [a folder, an archive or any Git repository](../requirements/features/022-install-packages-from-anywhere.feature). `require` starts with its `init.luau` or `init.lua`, at the top or else in `src`.
Without one, scripts load its files one by one.

In `init.luau`, load the files next to it with `@self` only, such as `@self/file`. One in `src` loads what is next to `src` with `./`. Luau does not look at the `.luaurc` next to
an `init.luau`. So one at the top finds the packages that it uses only where it is installed. To try it, load it as a package from another
project. One in `src` finds them in the repository too.

Other files can use names from the `.luaurc` next to them, if they lead to folders inside the package.

## Use other packages

Install each with `neoc install example/plums`, and commit the `loom.config.luau` and the `neoc.lock` that this has written. Projects that use your package read
only the first. The second is for whoever works on the package itself.

Name every package that you load in your `loom.config.luau`. A project may have one that you forgot, but your package does not find it there, and
`neoc install` warns whoever installs yours.

The `name` in `loom.config.luau` is the one that `require` gets in new projects, unless neoc has that alias itself or Luau cannot find something
by it. Then, and without a `loom.config.luau`, it is the name of the repository. If that cannot be used either, `neoc install`
fails, so a repository with the name `lute`, `neoc`, `rust`, `self` or `std` needs another `name`.

## Say what users have to allow

If your package loads modules that a script needs permission for, list them in a `neoc.json` at the top of the repository:

```json
{ "allow": ["@lute/fs", "plums"] }
```

`neoc install` shows this to whoever installs your package. It allows nothing: they still decide for each of their scripts. When somebody runs a script of the
repository itself, neoc [asks for these modules at once](../requirements/features/017-decide-what-a-script-may-reach.feature). Name the modules as `--allow` takes them,
so a native module of a package by the name of its repository in lower case. List only what your own files load. Each package that yours uses is shown with its own list.

## Release a version

```sh
git tag v1.2.0
git push origin v1.2.0
```

Then make a release of the tag on GitHub.

- To try a version before others get it, release `v1.2.0-rc.1` as a pre-release and install it by that version.
- To keep new users from a bad version, mark another one as the latest. Projects that have it already keep it until they name another.
- Never change a release: a project that has locked it gets an error the next time it downloads it. If you turn on GitHub's immutable releases,
  nobody can change one.

## What is left out

GitHub leaves some files out of a release, and neoc does not notice: those of submodules, and what `.gitattributes` excludes. Of files in
Git LFS it has only the pointers, unless you turn on "Include Git LFS objects in archives" for the repository. With `export-subst`
in `.gitattributes`, files can change after the release, which every project that has locked it then refuses.

neoc leaves out symbolic links itself, because not every system has them. Put the file there instead.

## Write a native module

A native module is a library in Rust that uses the crate `neoc-module`. That is published nowhere yet, so this needs a copy of this
repository. In `Cargo.toml`:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
neoc-module = { path = "../neoc2/crates/neoc-module" }
```

In `src/lib.rs`, once in the library, `export!` makes what `neoc` looks for in it:

```rust
use neoc_module::Module;

fn copies(text: &str, count: u8) -> String {
    text.repeat(count.into())
}

neoc_module::export!(|| Module::new().function("copies", copies));
```

To offer a crate as it is, [generate the module](#generate-one-from-a-crate) instead of writing it.

A function that takes a table, or an argument that can be left out, takes a [`neoc_module::Data`](../crates/neoc-module/src/data.rs), and one that returns a table returns that. A table is either a list without gaps or a map with
texts as names, and an empty one comes as a list. An
`Option` of a text, an `f64`, a boolean or `Data` is `nil` in the script if it is `None`. One that can fail returns a `Result` with an error that implements `neoc_module::ErrorCode`:
the script gets an error with a `code` and a `message`. An argument or a result with more than 4,194,304 values or 256 MB of text in tables is an error too. What is in several
places counts for each.

After printing text without a line ending, call `std::io::stdout().flush()`, with `use std::io::Write`, or the text is lost. It returns an error if nobody can get the text.

A script waits for each function until it returns. For one that can take long, use `function_on_thread` instead of `function`. The function stays the same, and only the coroutine that
calls it waits, while the others of the script go on. A script cannot call it where it cannot wait: in a metamethod such as `__index`, or in a function for `table.sort` or `string.gsub`. A module must not call it while it loads: `require` fails then, but the call and the rest of the module still run.
If the script closes that coroutine, the function goes on all the same, and the script waits for it before it ends. The end of `neoc`, such as with `exit`, ends it wherever it is. It can use as many threads as it likes, such as with `rayon`, or start a `tokio` runtime of its own and `block_on` it. [This example](../crates/neoc-module/examples/glob.rs)
searches folders on several threads, and to a script it is only `glob.find("shop", "**/*.luau")`.

At the top of the repository, next to `Cargo.toml`, goes `native.luau`, which says what its functions take and return. Nothing checks yet that this is true:

```luau
return (nil :: any) :: {
    copies: (text: string, count: number) -> string,
}
```

To try it, put the library next to that file as `native.so`, `native.dylib` or `native.dll`. In the same folder, a script `main.luau` with
`local pears = require("./native")` can use it. If that folder is called `pears`, run it with `neoc --allow pears main.luau`. Do not commit the library: `neoc install` refuses a package that has one among its files.

To publish it, keep `native.luau` at the top of the package's repository, also if its `init.luau` is in `src`. An `init.luau`
next to it gives scripts its functions with `return require("@self/native")`, and one in `src` with `return require("./native")`:
`@self` leads into the folder of the `init.luau`, and `./` to what is next to that folder. Name its systems in the package's `loom.config.luau`, next to `package`, by Rust's names:
`native = { systems = { "x86_64-unknown-linux-gnu", "aarch64-apple-darwin" } }`. Add
to the release one library for each, such as `native-x86_64-unknown-linux-gnu.so`, and a file `SHA256SUMS` with what `sha256sum native-*` prints.
A library for Linux works with the C library it was built with, and with newer ones, so build it on an old system.

Scripts need `--allow` with the name of the repository in lower case, whatever the `name` in `loom.config.luau` says: `--allow pears` for `Example/Pears`. `neoc install` refuses two packages with native modules
whose repositories have the same name, so choose one that no other is likely to have.

### Generate one from a crate

[`module-bindgen`](../requirements/MODULE-BINDGEN.md#now) writes the source and the types for the functions of a crate. The package uses the crate,
`neoc-module` and `luau-vm`, which the tool needs to plan. In its `Cargo.toml`:

```toml
[lib]
crate-type = ["cdylib"]
path = "native.rs"
```

Put an empty `native.rs` at the top of the repository, next to `Cargo.toml`, and run this there:

```sh
module-bindgen --native . shop
```

It writes `native.rs`, `native.luau`, which is then where a release needs it, and the report `native.md`. Commit the three. After an update of the
crate, run it again. The diff then shows each function that has come, changed or been lost, and `native.md` says why one is not there.

The files are for the system on which the command ran. A crate can offer different functions on others, so check that the library builds on
each system that you release. If the functions differ between them, write such a module by hand.

Each function holds up the script until it returns. Write a module by hand for one that can take long, with `function_on_thread`.
