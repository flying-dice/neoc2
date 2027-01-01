---
title: Publish a package
description: Check a manifest, publish locally and verify the archive in a second project. Keep public release a separate choice.
editorial:
  status: existing
  kind: procedure
  section: Scripts and packages
  audience: Luau developers
  reviewer: luna
---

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

The `name` in `loom.config.luau` is the one that `require` gets in new projects, unless neoc reserves that alias or Luau cannot find something
by it. Then, and without a `loom.config.luau`, it is the name of the repository. If that cannot be used either, `neoc install`
fails, so a repository with the name `neoc` or `self` needs another `name`.

## Say what users have to allow

If your package loads modules that a script needs permission for, list them in a `neoc.json` at the top of the repository:

```json
{ "allow": ["std-fs", "plums"] }
```

`neoc install` shows this to whoever installs your package. It allows nothing: they still decide for each of their scripts. When somebody runs a script of the
repository itself, neoc still [asks for each native module](../requirements/features/017-decide-what-a-script-may-reach.feature) when the script loads it. Name the modules as `--allow` takes them,
so a native module of a package by the name of its repository in lower case. List only what your own files load. Each package that yours uses is shown with its own list.

## Publish from the command line

Give the package a `name` and a `version` in its `loom.config.luau`. Then, in its folder:

```sh
neoc package check
neoc package publish --output ../releases
```

`check` says what is wrong, and lists the files that others will get: all in the folder, but `.git`, `neoc_packages` and, with a `Cargo.toml`, `target`.
**Look at that list before you publish,** because it also has files that Git ignores. Packaging refuses files and folders called `.env` or `.env.*`, except `.env.example`. Check the contents of every file before sharing it.

`publish` writes `../releases/pears-1.2.0`, with `pears.tar.gz` and `SHA256SUMS`. Share that folder as it is, such as on a network drive. Others install from it, and need nothing else of you:

```sh
neoc install ../releases/pears-1.2.0/pears.tar.gz
```

For the next version, change `version`. A version that is there already is never replaced.

### With a native module

Name its systems in `loom.config.luau`, as [below](#say-what-the-types-are), and commit `Cargo.lock`. On each of these systems, with Rust:

```sh
neoc package build
```

This writes the library and its record, `SYSTEM.json`, into `target/neoc-package`. It also says if `needs` in `loom.config.luau` [is not right](#say-what-the-library-needs). Bring the files of all systems into one folder, and publish from there:

```sh
neoc package publish --assets ../built --output ../releases
```

- **Build all of them from the same files.** `publish` refuses a library that was built of others. Only `loom.config.luau` can change after a build. It does not notice a change in a crate outside of the package.
- **`publish` reads each library and does not load it.** It looks at the system, the processor, the C library, the checksum and the entry for `neoc`. What the library needs of `neoc` comes from its record.
- **Keep the libraries beside the archive.** `neoc install` takes the one for its system from there, and refuses the package if there is none, or if `SHA256SUMS` is for another archive. So do not rename the archive, or mix files of two versions. An archive from a web address cannot have native modules.
- **A library can have 256 MB at most,** because `neoc install` takes no larger file. Debug information can make it that large: `strip = true` in the release profile of cargo leaves it out.
- Scripts need `--allow pears`, by the `name` of the package in lower case. In a release on GitHub, it is the name of the repository. So give both the same name.

### On GitHub

With [`gh`](https://cli.github.com) and your account in it, `publish` can also make the release. Push the tag first, and publish from a clean checkout of it:

```sh
git tag v1.2.0
git push origin v1.2.0
neoc package publish --output ../releases --github example/pears
```

`neoc install example/pears` takes the files from the tag, and the libraries from the release. So `publish` first downloads the tag, and refuses if it does not have exactly the files that it has checked. The repository must be public.
A version such as `1.2.0-rc.1` becomes a pre-release. **This publishes at once, for everybody.** Without `--github`, nothing leaves your computer.

Both the tag and the release are always on github.com. `publish` ignores `NEOC_GITHUB_URL`, which is for downloads by `neoc install`, and `GH_HOST`.

If `gh` fails, the folder in `../releases` is there all the same. Delete it before you try again.

## Release a version by hand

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

A function that takes any table takes a [`neoc_module::Data`](../crates/neoc-module/src/data.rs), and one that returns a table returns that. A list of texts can also be
a `Vec<&str>` or `Vec<&[u8]>`. A script can leave out an argument that is an `Option`, such as `Option<u32>`, `Option<u64>` or `Option<&str>`. For an `Option<u32>`, the text `"1"` is an error, though a script can pass it for a `u32`. A table is either a list without gaps or a map with
texts as names, and an empty one comes as a list. A result that is an `Option` is `nil` in the script if it is `None`, also
of a number, a text, a list or `Data`. A function can return 2 to 8 of these as a tuple, such as `(&str, u64)`, and the script gets as many results. An `Option` of such a tuple is one `nil` if it is `None`. An [object](#objects) can be in a tuple too. A library with a tuple, or with an `Option` of a 64-bit integer, needs a `neoc` that knows them: an older one refuses the whole module. A tuple of 4 or more needs a newer `neoc` than one of 2 or 3. Two functions can share a name with [`neoc_module::Either`](../crates/neoc-module/src/typed.rs), and a script gets the one for the kinds of what it passed. Both take the same number of arguments, and if one returns `()`, so does the other. If they differ in the kind of an argument, or one has an `Option`, a list or `Data`, the text `"1"` is no number at any argument, and no argument can be a 64-bit integer or an `Option` of one. If only one of the two returns a 64-bit integer, an `Option` of one or a tuple, or both return different ones, the pair does not compile. One that can fail returns a `Result` with an error that implements `neoc_module::ErrorCode`:
the script gets an error with a `code` and a `message`. An argument or a result with more than 4,194,304 values or 256 MB of text in tables is an error too. What is in several
places counts for each.

After printing text without a line ending, call `std::io::stdout().flush()`, with `use std::io::Write`, or the text is lost. It returns an error if nobody can get the text.

A script waits for each function until it returns. For one that can take long, use `function_on_thread` instead of `function`. The function stays the same, and only the coroutine that
calls it waits, while the others of the script go on. A script cannot call it where it cannot wait: in a metamethod such as `__index`, or in a function for `table.sort` or `string.gsub`. A module must not call it while it loads: `require` fails then, but the call and the rest of the module still run.
If the script closes that coroutine, the function goes on all the same, and the script waits for it before it ends. It also goes on after a limit has stopped the script: [let it ask](#stop-when-nobody-waits) if that would take long. The end of `neoc`, such as with `exit`, ends it wherever it is. It can use as many threads as it likes, such as with `rayon`, or start a `tokio` runtime of its own and `block_on` it. [This example](../crates/neoc-module/examples/glob.rs)
searches folders on several threads, and to a script it is only `glob.find("shop", "**/*.luau")`.

### Stop when nobody waits

A limit can stop the script or a request while a function runs on another thread. To notice that, add it with `function_that_can_ask` and take a `&Waiting` first:

```rust
use neoc_module::{Module, Waiting};

fn count(waiting: &Waiting, to: u32) -> u32 {
    let mut count = 0;
    while count < to && !waiting.is_over() {
        count += 1;
    }
    count
}

neoc_module::export!(|| Module::new().function_that_can_ask("count", count));
```

- **Ask between steps that end on their own.** Nothing wakes a function that blocks, so give each read or lock a time limit.
- **Return as soon as `is_over()` is true.** Nobody gets the result, and what the function has changed stays changed.
- **It stays false if the script only closes the coroutine:** the script still waits for the call before it ends. [Cancel that in Luau](#use-functions-of-neoc).
- A `neoc` that does not know this refuses the whole module: "'count' needs a newer version of neoc".

`tend` in [this example](../crates/neoc-module/examples/nursery.rs) does it.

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
- **Scripts should close large objects,** so offer a function for that. Their memory is the library's, and `neoc` does not count it for the limit of the script. Forgotten objects are collected
  in time only if the library [says how much it holds](#say-how-much-memory-the-library-holds). Without that, a script that opens many large ones in a loop and forgets them can fill the memory of the process.
- An object stays on the thread of the script. So a function on another thread cannot have one, and a method cannot run there. **A slow method holds up the whole script,** and no limit can end it.
  For what takes long, offer a function with `function_on_thread` that opens what it needs itself and returns plain data. If it needs something that
  stays open, see [below](#wait-for-something-that-stays-open).
- A function can return an `Option<Object<T>>`, and a `Result` of one: a script gets `nil` for a `None`. It cannot take one. Two functions that share a name with `Either` cannot have objects. A function that takes an `Object<T>` cannot also have an
  argument that is an `Option` or a list of texts: `neoc` has given the object away when these are checked, so a wrong value would destroy it.
- A function can give objects as several results, as in `(Object<Reader>, Object<Writer>)`, also with other values and in an `Option` of a tuple. Each is an object of its own in the script. If the function
  fails, the script gets none. An entry of a loop cannot have an object among several values. [Name `objects_in_results`](#say-what-the-library-needs) for this.
- A `neoc` that does not know objects, or what a module does with them, refuses the whole module: "'open' needs a newer version of neoc".

#### Say how much memory the library holds

Luau's collector sees only a small handle for each object. So that it also runs when forgotten objects hold a lot, let `neoc-module` count what the library allocates:

```rust
#[global_allocator]
static ALLOCATOR: neoc_module::CountingAllocator = neoc_module::CountingAllocator;
```

A library that `module-bindgen` generates has this already. `neoc` then collects as for its own objects: when the process holds 64 MB, and later twice as much as after the last collection, but at least 64 MB more.

- **It is no limit.** It only makes garbage go away sooner. What a script still holds stays, and no script is stopped for it.
- **It sees what Rust allocates.** For what C code or a memory map holds, call `neoc_module::hold_elsewhere` with the bytes when you get them, and with the same number below zero when you give them back.
- **A program has one global allocator.** So put it into the library itself, and not into a crate that others link too. If you use another allocator, wrap it: `neoc_module::Counting(Other)`.
- An older `neoc` loads such a library and does not collect for it.

#### Loops

For `for name in database do`, implement Rust's `IntoIterator` for a reference to the type, and name in `methods` what a script gets from each entry:

```rust
impl<'a> IntoIterator for &'a Database {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

fn methods(methods: Methods<Self>) -> Methods<Self> {
    methods.iterable(String::clone)
}
```

- The function cannot capture anything. It returns what a function can return, also an `Object`, with two exceptions. Nothing borrowed: return a `String` or `Vec<u8>` instead of a `&str` or `&[u8]`.
  And nothing that can be `nil`, where Luau would end the loop: no `Option`, `Data` or `()`.
  If it returns a `Result`, an `Err` is an error at the `for`, with its code.
- A type can be iterable in one way only.
- During a loop, functions can read the object. One that changes or takes it ends the loop: the next step is an error that names it, such as
  "'add' ended this loop, because it can change the Database".
- Each step is a call into the library.

#### Objects of another library

An object of one library is no object to another, also if both have the same Rust type, as each library was built apart. A function that gets one says so:
"this Duration is of another module, which has a type of its own". Convert it by its value, with functions that both libraries offer for it:

```luau
timer.wait_ms(timer.Duration.from_secs_f64(theirs:as_secs_f64()))
```

So a library that hands over a type that others have too should offer a function that reads it and one that makes it, as
[`clock`](../crates/neoc-module/examples/clock.rs) and [`timer`](../crates/neoc-module/examples/timer.rs) do.

`==` compares which object it is, not its value: two `Duration`s of 2 seconds are not equal, and `a:as_secs_f64() == b:as_secs_f64()` compares what they hold.

#### Containers

A module is compiled before anybody has written a script, so a map or a list cannot have a type of its own for each script. For what the script chooses, take and return
[`neoc_module::Item`](../crates/neoc-module/src/item.rs): a boolean, a number, a text, a `u64` or an `i64`, which comes back as it went in. Take a `Key` for what you compare or hash,
as a key of a map: it refuses NaN. [This example](../crates/neoc-module/examples/stock.rs) has a map of prices:

```rust
use std::collections::BTreeMap;

use neoc_module::{CountingAllocator, Item, Key, Methods, Module, Object, ScriptObject};

/// So that forgotten maps with much in them are collected in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct Prices(BTreeMap<Item, Item>);

impl ScriptObject for Prices {
    const NAME: &'static str = "Prices";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("set", set).add("get", get)
    }
}

fn open() -> Object<Prices> {
    Object::new(Prices(BTreeMap::new()))
}

fn set(prices: &mut Prices, item: Key, price: Item) -> Option<Item> {
    // So that a script gets an error where Rust would end the program without memory.
    neoc_module::room_for_parts();
    prices.0.insert(item.0, price)
}

fn get(prices: &Prices, item: Key) -> Option<Item> {
    prices.0.get(&item.0).cloned()
}

neoc_module::export!(|| Module::new().function("open", open));
```

To let scripts [loop over](#loops) the keys, implement `IntoIterator` for `&Prices` with `btree_map::Keys`, and name `methods.iterable(Item::clone)`.
For `for item, price in prices do`, take `btree_map::Iter`, and name `methods.iterable(|(item, price): (&Item, &Item)| (item.clone(), price.clone()))`.

- Items are ordered and hashed in the same way in every package: booleans, numbers, texts by their bytes. `5` and the `u64` 5 are one key.
- A function returns an `Item`, or an `Option<Item>` for one that need not be there, also as one of several results. It cannot take an `Option`.
- The first value of an entry of a loop cannot be an `Option`, since Luau ends a loop at `nil`. The others can be.
- **No tables, functions or objects.** A script gets an error that says so.
- **`neoc` does not count what a container holds for the memory limit of the script.** A script that fills one without end can fill the memory of the process.
  The allocator above says [how much memory the library holds](#say-how-much-memory-the-library-holds), so that forgotten containers are collected in time.
  Rust ends the program when a container needs memory and there is none. Call `neoc_module::room_for_one(&mut list)` before a `push`, or
  `neoc_module::room_for_parts()` before an insertion into a tree, and the script gets the error `not enough memory` instead.
- A text that a function returns as an item can have 256 MB at most.
- A `neoc` that does not know items refuses the whole module: "'set' needs a newer version of neoc".

### Wait for something that stays open

A connection stays open, and each of its operations can take long. An object cannot go to another thread, and a function there cannot have one. So split each operation in two,
as [this example](../crates/neoc-module/examples/oven.rs) and [its Luau file](../crates/neoc-module/examples/oven.luau) do:

1. A method starts the operation in a runtime of the library, does not wait for it, and returns a ticket, which is a text.
2. A function with `function_on_thread` takes the ticket and waits for the result, half a second at most. Without one it returns `None`.
3. A Luau function calls the first, then the second until there is a result. It also calls the script's callbacks: a library cannot.

- **Have one runtime for the library,** in a `static`, and not one for each call. What `tokio` opens, such as a socket, works only as long as the runtime it was opened in.
- **A stopped script does not stop the operation.** The function that waits for the ticket can [ask](#stop-when-nobody-waits) whether a limit has stopped the script, but nothing tells the library that a coroutine was closed, or that a request was stopped between two waits. So give each operation a time limit of its own, and
  offer a function that cancels one.
- **Freeing the object must end its operations** and wake who waits for them, without waiting itself. The same code then serves a close, the collector and the end of the script.
- **Hold the object in Luau while you wait,** as `self` does in the example. Otherwise the collector can close it meanwhile.
- **Limit what nobody fetches:** how many operations an object can have, and how long a result is kept.
- **After a cancel, a connection can still get the answer.** Do not give it to the next operation: number them, or close the connection.
- A ticket must be hard to guess, because it works for whoever has it. Keep it inside of the package.

#### Futures that stay on their thread

The runtime of a library cannot run a future that is not `Send`, such as that of an `async fn` that uses a `thread_local!`. Keep it in an object instead, which never leaves the
script's thread, as [this example](../crates/neoc-module/examples/hive.rs) and [its Luau file](../crates/neoc-module/examples/hive.luau) do:

1. A function makes the future and returns an object that has it, with a ticket. Nothing runs yet.
2. A method polls it once, inside of `runtime.enter()`, with a waker that sets a flag. It returns the result, or `None`.
3. A function with `function_on_thread` takes the ticket and waits for the flag, half a second at most.
4. A Luau function polls, waits and polls again until there is a result, and holds the object meanwhile.

- **Clear the flag before the poll,** and nowhere else. Otherwise a wake between the poll and the wait is lost.
- **Poll in [a coroutine of the package's own](#use-functions-of-neoc),** as the example does. It cancels the call once the script has closed the coroutine that waits. A future that nobody polls stands still, as after a limit
  has stopped its request, until the collector drops it.
- **Look at what your crate moves into a future.** If that is the connection or its queue, dropping the future loses it. Then keep the future in the object of the connection, so that a cancel only ends the wait.
- **Drop the future inside of `runtime.enter()` too,** and wake who waits for it.
- **Give scripts an object for each handle, and not its number.** Two VMs can be on one thread, and a number works in both.
- **Put all functions that use a handle into one library.** Another one has its own copy of the crate, and of its `thread_local!`s.

### Use functions of neoc

Some things only `neoc` can do: give a function a turn of its own, create a VM, parse and compile Luau, or say what the script's arguments are. A library names the functions that it needs, and `neoc` puts its own there:

```rust
use neoc_module::{Module, NeocFunction};

neoc_module::export!(|| Module::new()
    .from_neoc(NeocFunction::Spawn)
    .from_neoc(NeocFunction::Wait));
```

The Luau files of the package then have `native.spawn` and `native.wait`. The library cannot call them. [`NeocFunction`](../crates/neoc-module/src/neoc_function.rs) has all of them, and what each does.
[This example](../crates/neoc-module/examples/nursery.rs) and [its Luau file](../crates/neoc-module/examples/nursery.luau) use them.

- **Build the rest in Luau.** A callback is a call.
- **Wait in a coroutine of the package's own,** as the example does. The script's coroutine only yields until a local variable says that it is over. The package's own sets that in one turn and resumes it in the next, with two calls of `defer`. Otherwise a script that resumes its coroutine early gives it
  a wrong result, and one that was closed still gets the error of the call that it waits for. Check `coroutine.isyieldable()` before you start anything.
- **Cancel when the script's coroutine is closed:** the package's own sees by `coroutine.status` that it is dead. `coroutine.finally` is quicker, but an error of a script that has called it no longer
  decides the exit status. Once a host stops a request, no Luau runs at all. So keep a time limit for each operation, and [let a function that waits ask](#stop-when-nobody-waits).
- **Let an object own what runs,** so that it ends with the VM too: no Luau runs then.
- **`script_arguments` returns the script's name and what is behind it,** as whoever runs the script gave them: `neoc run.luau pears` gives `run.luau` and `pears`, and no flags of `neoc`. They are bytes, which need not be UTF-8, in a new list on each call. Another VM has those of the script, and a program that hosts scripts may give none.
- **`resume` and `defer_self` are Lute's `task.resume` and `task.deferSelf`,** and `parse`, `parse_expr` and `create_span` its `luau.parse`, `luau.parseExpr` and `luau.span.create`. An error about an argument can name the function as your table does, such as `parse_expr`.
- **`load` gives a source the script's globals,** not those of the package. Pass a table as the third argument to keep them apart.
- **`create_vm` finds a path from the file that calls it,** as `require` does. Offer it as it is, `create = native.create_vm`, and your users' paths start at their files. In a function of your own, they start at yours, and `pcall(create, path)` has no file to start from.
- Whoever allows your module allows this too, and `neoc` does not ask again, also to see the script's arguments. Another VM has the permissions of the script.
- A `neoc` that does not know a function refuses the whole module: "'spawn' needs a newer version of neoc".
- `neoc` has all of them. Another program that runs scripts with `luau-vm` chooses what it offers, and refuses the whole module if one is missing: "'type_of_module' is not offered by this program".

### Share the program with the host

A library runs inside of the program that runs the script. Four functions of `neoc` help a package not to get in its way:

```rust
use neoc_module::{Module, NeocFunction};

let neoc = Module::new()
    .from_neoc(NeocFunction::FlushOutput)
    .from_neoc(NeocFunction::Exit)
    .from_neoc(NeocFunction::ReadInput)
    .from_neoc(NeocFunction::ShareInput);
```

- **Call `flush_output()` before your library writes to stdout.** What `print` wrote waits in a buffer, so your text can come out first. This does not flush your library's own buffer: Rust in your library has one of its own, so call `flush()` there.
- **End the program with `exit(status)`,** and not from the library. `_exit` loses what the script printed. `std::process::exit` and C's `exit` write that out, but lose what other libraries still have on the way, and clean up what other VMs may still use on their threads.
- **Read stdin with `read_input()`.** It gives up to 64 KiB, which need not be a whole line, and `nil` at the end. The other coroutines go on, and `neoc` does not ask its permission question while it reads, so the answer and your input cannot get mixed up.
- **Call `share_input()` before your library starts a program that gets its stdin.** It waits for a question that `neoc` is asking, and reads nothing. From then on `neoc` asks nothing for the rest of the run, so that program cannot get an answer. Nothing takes this back, also if the program does not start, or has ended: what it has started can still read. `read_input` goes on as before.

A library with output of its own on the way, such as in a queue for a thread that writes it, would lose it when the program ends. Add a flush hook:

```rust
use std::time::Duration;

use neoc_module::Module;

/// Writes out what was queued before this call. False if not all of it is written within `limit`.
fn flush(limit: Duration) -> bool {
    true
}

neoc_module::export!(Module::new, flush: flush);
```

- `neoc` calls it before the program ends, also after an error of the script, and before it asks something at the terminal. It waits for 2 seconds at most, and asks nothing if you are not done.
- It runs on any thread, several times, and also while other calls into your library run. Return within the limit.
- [This example](../crates/neoc-module/examples/ledger.rs) has a queue, and [its Luau file](../crates/neoc-module/examples/ledger.luau) calls `flush_output` before it writes, and `share_input` before it starts a program.
- An older `neoc` loads a library with a hook and does not call it.
- What ends the program from outside, such as a signal or a reader of stdout that is gone, calls no hook.

What a library keeps open for a VM, such as a file or a pipe, must be closed before the program waits for anything, because somebody can wait for it: another VM, or who reads a program.

- **Keep it in an [object](#objects).** `neoc` frees the object when the script has ended, also with an error, or when nothing has it any more, and `Drop` closes it then.
- **`exit` frees no object.** If it matters then, add a release hook, which closes what the VM of the calling thread has. `neoc` calls it in `exit`, also when another package calls that. The hook cannot reach into an object. So keep the file itself in a `thread_local!`, and in the object only its number, whose `Drop` removes the file there:

```rust
use std::{cell::RefCell, collections::HashMap, fs::File};

use neoc_module::Module;

thread_local! {
    /// What the VM of this thread has open, by the numbers in its objects.
    static OPEN: RefCell<HashMap<u32, File>> = RefCell::default();
}

fn release() {
    // It is gone already if the thread is ending.
    let _ = OPEN.try_with(|open| open.borrow_mut().clear());
}

neoc_module::export!(Module::new, release: release);
```

- It runs on the thread of the VM, after what was printed is out. It can run several times, and on a thread that never used your library.
- Do not wait in it, and do not touch what other threads have: their VMs still run. It cannot call `neoc`.
- It is not called before a question, nor at the end of the script, where `neoc` frees the objects.
- With a flush hook too: `export!(module, flush: flush, release: release)`.
- [This example](../crates/neoc-module/examples/sluice.rs) keeps pipes open in this way.
- An older `neoc` loads a library with this hook and does not call it.

`neoc` only knows of who reads through it, or says so. **A library that reads stdin by itself, or that starts a program with the same stdin without `share_input()`, can still get the answer to a question of `neoc`.** Either can also take what another part of the script waits for, with or without `share_input()`.

#### Without these functions

A program that offers none of them, or an older `neoc`, refuses a package that names one. For these, a library can do some of it by itself. [This example](../crates/neoc-module/examples/bell.rs) and [its Luau file](../crates/neoc-module/examples/bell.luau) do it:

- **Write behind what `print` has printed.** `print` queues its text in the C library. Call `fflush` with a null pointer first, then write to Rust's stdout and flush it.
- **End the program.** Call `fflush` in the same way, then `_exit` with the status. No VM is closed, and nothing that waits goes on.
- **Get the script's arguments.** A library only sees those of the whole program. [`script_arguments`](#use-functions-of-neoc) gives the script's. For a program that does not offer it, let the script pass its own, such as with `bell.open(...)`.

This has limits:

- It works only if the library and the program share the C library.
- A library cannot see what another installed library still has queued. That text is lost or comes late. With `exit`, the program has each library with a flush hook write it out.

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

For a type that scripts can [loop over](#loops), Luau's checker needs the type of a value with a metatable. Its `__iter` says what a loop gives, with a `?`
for its end, and the methods are behind `__index`. The checker then knows that `name` in `for name in database do` is a `string`:

```luau
export type Database = typeof(setmetatable({} :: {}, {} :: {
    __iter: (Database) -> () -> string?,
    __index: {
        count: (self: Database) -> number,
    },
}))
```

To try it, put the library next to that file as `native.so`, `native.dylib` or `native.dll`. In the same folder, a script `main.luau` with
`local pears = require("./native")` can use it. If that folder is called `pears`, run it with `neoc --allow pears main.luau`. Do not commit the library: `neoc install` refuses a package that has one among its files.

To publish it, use [`neoc package`](#with-a-native-module), or do the same by hand. Keep `native.luau` at the top of the package's repository, also if its `init.luau` is in `src`. An `init.luau`
next to it gives scripts its functions with `return require("@self/native")`, and one in `src` with `return require("./native")`:
`@self` leads into the folder of the `init.luau`, and `./` to what is next to that folder. Name its systems in the package's `loom.config.luau`, next to `package`, by Rust's names:
`native = { systems = { "x86_64-unknown-linux-gnu", "aarch64-apple-darwin" } }`. Add
to the release one library for each, such as `native-x86_64-unknown-linux-gnu.so`, and a file `SHA256SUMS` with what `sha256sum native-*` prints.
A library for Linux works with the C library it was built with, and with newer ones, so build it on an old system.
`neoc install` takes the library for the exact name of the system that it was built for, so one for `-gnu` and one for `-musl` are apart, and
a package with only one of them is refused on the other.

#### Any value

For a function that does nothing with a value but take it, as Rust's `drop` and `std::mem::forget` do, take a
[`neoc_module::Anything`](../crates/neoc-module/src/item.rs). A script can pass any value, also `nil`, a table or a function, and the library
gets nothing of it.

- An [object](#objects) is gone for the script, whether it is one of this library, of another one or of `neoc`. `neoc` frees it once your function has returned, if the `Anything` was dropped.
  If you forget the `Anything`, the object is never freed. A panic in the destructor of an object does not reach the script.
- It runs on the thread of the script, so not with `function_on_thread`, and it cannot be in an `Either`.
- As a function that takes an `Object<T>`, it cannot also have an argument that the library checks, such as an `Option<u32>` or a list of texts.

#### Say what the library needs

A library that uses more than the first native modules could needs a `neoc` that knows it. Name that in `loom.config.luau`, so that nobody installs a package that does not work for them:

```luau
native = {
    systems = { "x86_64-unknown-linux-gnu", "aarch64-apple-darwin" },
    needs = { "objects", "spawn" },
}
```

| Name | The library has |
|---|---|
| `objects` | an [object](#objects) as an argument or a result, or a type with methods |
| `optional_objects` | a function that returns an `Option` of an object. Name `objects` too |
| `loops` | a type that scripts can [loop over](#loops). Name `objects` too |
| `optional_integers` | an `Option<u64>` or `Option<i64>` as an argument or a result |
| `several_results` | a function that returns 2 or 3 values without an object, as a tuple or as pairs in a pair |
| `listed_results` | a function that returns 4 to 8 values, in the same way |
| `objects_in_results` | a function that returns an [object](#objects), or an `Option` of one, as one of 2 to 8 values. Name `objects` too, and `listed_results` for 4 or more |
| `several_in_loops` | a type whose [loop](#loops) gives a tuple for each entry. Name `loops` and `several_results` too |
| `items` | a [`neoc_module::Item` or `Key`](#containers) as an argument, a result or an entry |
| `anything` | a [`neoc_module::Anything`](#any-value) as an argument |
| `can_ask` | a function that [asks whether anybody waits](#stop-when-nobody-waits), also each `async fn` of a generated module |
| `spawn`, `wait`, `create_vm` and so on | this [function of neoc](#use-functions-of-neoc), by the name that it has in scripts |

- **`neoc install` refuses the package before it downloads the library,** also with `--locked`, and if the package is there already: "it needs a newer version of neoc, for `objects`".
- **A script that loads the module gets the same error before the library is opened,** so none of its code has run. That happens if another `neoc` has installed the package.
- **In an installed package, a `loom.config.luau` that is missing or broken is an error too,** before the library is opened. In any other folder, `neoc` never needed one, so there it counts as no list.
- **A program that hosts scripts can leave out functions of `neoc`.** Then the error is "it needs what is not offered by this program: `spawn`", and an update does not help.
- **Without `needs`, a package works as before:** `neoc` finds out what the library needs once it has opened it.
- **A name that is missing in the list brings back that late error, and one too many locks out users for nothing.** [`native-release`](../crates/native-release/src/main.rs), which is in this repository, compares the list with the libraries that you have built, and says what to write.
- One list is for all systems, so name what any of the libraries needs.
- Do not list [how much memory the library holds](#say-how-much-memory-the-library-holds): an older `neoc` loads such a library too.

What the list cannot do:

- **A `neoc` from before `needs` does not look at it.** It installs the package, opens the library, which runs code of it, and only then refuses it: "'open' needs a newer version of neoc". This includes version 0.0.1.
- **It says nothing about the system.** `systems` names the systems, processors and C libraries that you have built for, and a package without yours has an error of its own. A `neoc` that has all that
  a library needs can still be on a system for which there is no library, or one that is too old for it.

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

For the `async fn`s of the crate, turn on the feature `async`: `neoc-module = { path = "..", features = ["async"] }`. Without it, they are not
in the module, and the report says so.

It writes `native.rs`, `native.luau`, which is then where a release needs it, and the report `native.md`. Commit the three. After an update of the
crate, run it again. The diff then shows each function that has come, changed or been lost, and `native.md` says why one is not there.

The command sees the crate as a debug build has it. If a crate has its [global allocator](#say-how-much-memory-the-library-holds), or other items,
only in release builds, use `--release`: `module-bindgen --native . --release shop`. The sign is that `cargo build --release` fails, and rustc says
that there are two global allocators.

#### Leave out a function

The module offers all of the crate that it can. Name what scripts should not get in the package's `Cargo.toml`, by its path in `native.md` and with a
reason, and run the command again:

```toml
[package.metadata.module-bindgen.functions-left-out]
"shop::exit" = "it would lose what the script has printed"
"shop::Till::open" = "it waits for a person"

[package.metadata.module-bindgen.loops-left-out]
"shop::Orders" = "it waits for the next order"
```

- **It is gone from the library,** so a script that requires `native` itself does not find it either. It is also gone from `native.luau`, and `native.md` has your reason.
- **Constructors and methods are functions too.** If you leave out the only function that gives a type, scripts have no value for its other methods.
- **A loop that you leave out is an error when the script runs.** Luau's checker does not find it before.
- **An entry that matches nothing is an error,** such as after an update of the crate, and no file is written.
- **For several systems, each of them must have it.** If only some do, name them as `native.md` does: `"shop::drive" = { reason = "scripts have no drives", only-on = ["windows"] }`.
  Then look in `native.md` whether the others have the same function under another path, and add an entry for that.
- **Look for other functions that do the same.** Only what you name is left out, and a new version of the crate can add more.

To put a function of your own in its place, add it in `init.luau`:

```luau
--!strict
local native = require("@self/native")

local function exit(status: number)
    error(`shop wants to exit with {status}`)
end

-- A copy, since the table of `native` is the same for every file.
local shop = table.clone(native) :: any
shop.exit = exit
return shop :: typeof(native) & { exit: typeof(exit) }
```

Scripts then get yours from the package, and nothing under that name from `native`. A method cannot be replaced like this: the methods of an object are in
the library.

#### What the module can carry

Scripts hold values of the crate's types as [objects](#objects), if the crate has a public name for the type. A type parameter without a default is
what the script chooses, as in [a container](#containers): a map of the crate, or one of Rust that the crate passes on with `pub use`, takes booleans,
numbers, texts, `u64` and `i64`. A function cannot take an `Option` of such a value. A function that only takes a value, as Rust's `drop` does, takes
[any value](#any-value). Before a
call that makes one of Rust's own containers grow, the module asks for the memory, and a script gets the error `not enough memory` if there is none.
It cannot know how much a container of the crate itself needs, and only asks for a few kilobytes. So let its methods call `try_reserve` before they grow, and
return the error: without memory, Rust ends the program.

The methods of an object are the functions in the table of its type that take such a value first, so `shop.Basket.count(basket)` and
`basket:count()` are the same. A function can return an `Option` of one, which `native.luau` types as `Basket?`.

Scripts can [loop over](#loops) such a value if Rust can loop over a reference to it, and `native.luau` says what each entry is. The entries are what the
bindings give, so a text or a value that Rust copies is a copy, and an object is the script's own. An entry is one value or a pair of them, as for the
keys and values of a map: `native.md` says why a type has no loop, such as for a pair with an object in it. A system can have another loop than the next, or none. A `for` there
is Luau's own error then.

Once one function takes or returns an object, the module needs a `neoc` that knows objects: an older one refuses
the whole module, also its other functions. [Say so](#say-what-the-library-needs) in `loom.config.luau`, so that this is refused when the package is installed.

Without `--target`, the files are for the system on which the command ran, and a crate can offer other functions on others.

#### One package for several systems

Name each system that you release, by Rust's names:

```sh
rustup target add x86_64-unknown-linux-gnu aarch64-apple-darwin x86_64-pc-windows-msvc
module-bindgen --native . --target x86_64-unknown-linux-gnu --target aarch64-apple-darwin --target x86_64-pc-windows-msvc shop
```

One `native.rs` and one `native.luau` are for all of them, and the documentation in the latter says which system has what.
`native.rs` has a `#[cfg(..)]` where they differ. A function or a method that only some have is on the others too, and a call there is
an error such as "frost: scripts only get it on linux". The command tells systems apart by their system and processor, so
it takes only one of two that differ in the C library: one `native.rs` cannot be for both `x86_64-unknown-linux-gnu` and `-musl`.

The command builds no library. What is still yours to do:

- Build the library for each system that you named, on that system or with a C compiler and linker for it.
- Try each one. The tool has rustc build the source for each, but links nothing and runs nothing.
- Name the same systems in `loom.config.luau`, and add one library for each and `SHA256SUMS` to the release, as
  [above](#write-a-native-module).
- Run the command again with the same `--target`s after an update of the crate.

A generated module has functions with up to 8 results, also ones that are missing together, and with 64-bit integers that can be missing. Each value of a pair in another pair is a result of its own.
Objects can be among them. A pair that ends with an `Option` of a pair is not there, such as `(u32, Option<(u32, u32)>)`, nor is a loop with a pair in each entry, or with an object among the values of each, and `native.md` says at its end what else is not. A module with several results or an optional
64-bit integer needs a `neoc` that knows them, and 4 results or more need a newer one than 2 or 3, as do objects among several results: an older one refuses the whole module with "needs a newer version of neoc".

A generated module converts no number to a text, and no text to a number, where Rust's caller could pass either. So `max(10, 9)` of std is an
error and not `"9"`. A function that takes only a text in Rust takes a number too, as Luau's own functions do. For this it uses
[`neoc_module::Exact`](../crates/neoc-module/src/typed.rs), so the package needs a `neoc-module` that has it.

Each function holds up the script until it returns, but for an `async fn`. Write a module by hand for any other that can take long, with
`function_on_thread`.

#### `async` functions

A generated module waits for an `async fn` with [`neoc_module::block_on`](../crates/neoc-module/src/block_on.rs), which a module that you
write can call in a function for `function_that_can_ask` too. Only the coroutine that calls it waits. All calls share one `tokio`
runtime of the library, with timers and whatever else your crate turns on in `tokio`.

- **A limit that stops the script or a request drops the future,** within a moment if it waits in an `await`. One that blocks its thread goes on
  until it returns, and tasks that the crate has spawned itself go on too.
- **A script that closes the coroutine does not cancel the call:** the script still waits for it before it ends.
- **A call that waits holds one of the threads of `neoc`,** of which there are 512. Further calls wait for a free one.
- **The future must be `Send`,** because the module runs it on another thread than the script's. A function whose future is not is left out, and
  the report says so. If an `async fn` of your crate uses state of its thread, such as a `thread_local!`, make its future stay there:
  [how](../requirements/MODULE-BINDGEN.md#now). To offer it all the same,
  write [an object that keeps the future](#futures-that-stay-on-their-thread). **A function that uses such state and has a `Send` future cannot be recognised:** it is in the
  module, and does not find there what the thread of the script has.
- **An object cannot go with it:** an `async fn` that gives one is not in the module. One that takes one is not in the bindings either.
- The module needs a `neoc` that knows [functions that can ask](#stop-when-nobody-waits): an older one refuses the whole module.
