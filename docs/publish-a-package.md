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

### Objects

For what stays open, such as a database, a function returns a [`neoc_module::Object`](../crates/neoc-module/src/object.rs), and scripts hold it. Its type
implements `neoc_module::ScriptObject`, which gives the name that `typeof` returns, and the methods that scripts call as `database:count()`:

```rust
use neoc_module::{Methods, Module, Object, ScriptObject};

struct Database(Vec<String>);

impl ScriptObject for Database {
    const NAME: &'static str = "Database";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("add", add).add("count", count).add("close", close)
    }
}

fn open() -> Object<Database> {
    Object::new(Database(Vec::new()))
}

fn add(database: &mut Database, name: &str) {
    database.0.push(name.to_owned());
}

fn count(database: &Database) -> u32 {
    database.0.len() as u32
}

fn close(_database: Object<Database>) {}

neoc_module::export!(|| Module::new().function("open", open));
```

- A function reads an object as `&T`, changes it as `&mut T`, and takes it as `Object<T>`. A method is a function that has its object first.
  A type needs no other mention than in the functions and methods that use it.
- To close an object, offer a function that takes it, as `close` does. After that, use of it is an error that names the function. Without one, the object is freed only when Luau's collector
  finds that the script cannot reach it, or when the script ends, and what is slow then holds up the script.
- **Scripts have to close large objects,** so offer a function for that. Their memory is the library's: `neoc` does not count it for the limit of the script, and it does not make `neoc` collect garbage. A script that
  opens many large ones in a loop and forgets them can fill the memory of the process.
- An object stays on the thread of the script. So a function on another thread cannot have one, and a method cannot run there. **A slow method holds up the whole script,** and no limit can end it.
  For what takes long, offer a function with `function_on_thread` that opens what it needs itself and returns plain data. If it needs something that
  stays open, see [below](#wait-for-something-that-stays-open).
- A function cannot take or return an `Option` of an object, and scripts cannot loop over one.
- An object of one library is no object to another, also if both have the same Rust type.
- A `neoc` that does not know objects refuses the whole module: "'open' needs a newer version of neoc".

### Wait for something that stays open

A connection stays open, and each of its operations can take long. An object cannot go to another thread, and a function there cannot have one. So split each operation in two,
as [this example](../crates/neoc-module/examples/oven.rs) and [its Luau file](../crates/neoc-module/examples/oven.luau) do:

1. A method starts the operation in a runtime of the library, does not wait for it, and returns a ticket, which is a text.
2. A function with `function_on_thread` takes the ticket and waits for the result, half a second at most. Without one it returns `None`.
3. A Luau function calls the first, then the second until there is a result. It also calls the script's callbacks: a library cannot.

- **Have one runtime for the library,** in a `static`, and not one for each call. What `tokio` opens, such as a socket, works only as long as the runtime it was opened in.
- **A stopped script does not stop the operation.** `neoc` does not tell the library that a coroutine was closed or a request has reached its limit. So give each operation a time limit of its own, and
  offer a function that cancels one.
- **Freeing the object must end its operations** and wake who waits for them, without waiting itself. The same code then serves a close, the collector and the end of the script.
- **Hold the object in Luau while you wait,** as `self` does in the example. Otherwise the collector can close it meanwhile.
- **Limit what nobody fetches:** how many operations an object can have, and how long a result is kept.
- **After a cancel, a connection can still get the answer.** Do not give it to the next operation: number them, or close the connection.
- A ticket must be hard to guess, because it works for whoever has it. Keep it inside of the package.

### Say what the types are

At the top of the repository, next to `Cargo.toml`, goes `native.luau`, which says what its functions take and return, also [to an editor](use-an-editor.md). Nothing checks yet that this is true:

```luau
return (nil :: any) :: {
    copies: (text: string, count: number) -> string,
}
```

The type of an object is a table with its methods, which each take the object first:

```luau
export type Database = {
    add: (self: Database, name: string) -> (),
    count: (self: Database) -> number,
    close: (self: Database) -> (),
}

return (nil :: any) :: {
    open: () -> Database,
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

Scripts hold values of the crate's types as [objects](#objects), if the crate has a public name for the type and each of its type
parameters has a default. Their methods are the functions in the table of the type that take such a value first, so `shop.Basket.count(basket)` and
`basket:count()` are the same. Once one function takes or returns an object, the module needs a `neoc` that knows objects: an older one refuses
the whole module, also its other functions.

The files are for the system on which the command ran. A crate can offer different functions on others, so check that the library builds on
each system that you release. If the functions differ between them, write such a module by hand.

Each function holds up the script until it returns. Write a module by hand for one that can take long, with `function_on_thread`.
