# Module bindgen

Turns a Rust crate into a Luau module. Scripts get the crate's functions and types under their Rust names, and whoever writes the scripts needs no
Rust.

It is a build tool: neither `neoc` nor `luau-vm` depends on it.

## One process for every crate

A compiled crate goes in. The bindgen makes one plan from it, and everything that comes out is printed from the plan:

- **the bindings**: Rust source that connects each function to `luau-vm`, without `unsafe`
- **the Luau types**: what the checker and editors know about the module, with the crate's own documentation
- **the report**: every public item of the crate, either offered, or not and why

"Offered" means that a function has a binding, and that a module or a type can be a table around some. The program that runs the scripts decides
whether they get them, as with a function that ends the process.

Rust's standard library was the first crate. What is offered may not depend on that, on the name of a crate, or on who wrote it: a developer who wants
to offer functions of their own puts them into a crate, and it goes the same way.

Everything that can be offered is offered, so that scripts can work with all of a crate from the start. A module with a small, chosen surface is a
crate of its own.
A package with a native module can [leave out](#leave-out-functions) what it does not want to offer.

## How it works

It links rustc's own libraries, as Clippy and Miri do. So names, types and documentation all come from rustc:

1. **Names:** rustc has already resolved which public names lead to which item.
2. **Calls:** rustc knows whether the traits of `luau-vm` take and give the types of a function. Where Rust lets the caller choose a type, the bindgen
   only tries `f64` and `&str`, so a function that needs `bool` or `&[u8]` there is not offered. What is [in a
   container](#values-that-scripts-hold) can be a number, a text, a boolean, a `u64` or an `i64`. A function that can do nothing with a value but take
   it, such as `std::mem::drop`, takes any.
3. **Build:** rustc builds the bindings together, each as `vm.offer(c"..", BINDING)`, down to machine code. Only what it accepts is offered. If two
   cannot be in one program, the first one is.

A binding is the function itself, or a closure around the call where `luau-vm` needs one, such as for an error, which gets [a
code](../decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md).

## What a script can count on

- Nothing is missing in silence. Reading a name that is refused is already an error, with the reason. The types leave it out, and so does a loop over
  the module.
- The module and its types list the same functions, with the same arguments and results.
- Memory is always safe, also when a script changes a map in the middle of a loop over it, or uses a value that is gone.
- Whole numbers of 64 bits keep every digit.

## Now

The plan, [the report](features/011-see-what-scripts-get-of-a-crate.feature), [the Luau
types](features/014-check-scripts-against-a-crate.feature), [the bindings](features/015-offer-a-crate-to-scripts.feature) and
[a native module](features/030-make-a-native-module-from-a-crate.feature).

### In a project of its own

With `neoc-build`, `cargo build` is all it takes: it generates the native module of a whole crate and compiles it. Nothing has to be installed before,
and [no generated file is committed](../decisions/2027-01-02-generate-bindings-while-cargo-builds.md). `Cargo.toml`:

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
neoc-module = { git = "https://github.com/flying-dice/neoc2.git", features = ["async"] }

[build-dependencies]
neoc-build = { git = "https://github.com/flying-dice/neoc2.git" }
```

Both have to be of the same commit. `build.rs` names the crate, `std` or one of the `dependencies`:

```rust
fn main() {
    neoc_build::bind("std");
}
```

`src/lib.rs` is the library:

```rust
include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
```

`rust-toolchain.toml` has our Rust version, and rustup installs the rest with it:

```toml
[toolchain]
channel = "1.100.0"
components = ["rustc-dev", "llvm-tools"]
```

`native.luau` and `native.md` are in `OUT_DIR` too. They are for the system that cargo builds for. What the package
[leaves out](#leave-out-functions) stands in its own `Cargo.toml`. A change to a crate that the project has by its `path` generates them again.

### By hand

In a checkout of this repository, this installs `module-bindgen`:

    cargo install --debug --locked --path crates/module-bindgen

Without `--debug` it does not link on Windows, where rustc's libraries do not work with the `lto` of our release builds.

In the folder of a package that uses `luau-vm` and a crate `shop`, this prints the report of `shop`:

    module-bindgen shop

And this prints its Luau types:

    module-bindgen --types shop

And this prints its bindings, for a file `bindings.rs` of the package:

    module-bindgen --bindings shop

The package passes them to `luau-vm`, and then `require("@rust/shop")` works in its scripts. This gives every script of the VM
every function, so it is for scripts that you trust:

    vm.add_require(files, &[bindings::MODULE], luau_vm::Everything)?;

For scripts that are not to get every module, the package passes a value of its own instead of `Everything`. Its type implements the
trait `luau_vm::Permissions`, which says which modules they get. [Why it is by module](../decisions/2026-12-25-allow-scripts-modules-by-name.md).

For users of `neoc`, this writes [a native module](http://pages.beluga-sirius.net/neoc2-docs-9678d1/publish-a-package.html#generate-one-from-a-crate) into a folder that is there, for
a package that also uses `neoc-module`: `native.rs`, the source of the library, its `native.luau`, and the report `native.md`. A native module
carries less than bindings do, and the report says why for each item and each signature that it does not have. Scripts hold values of the
crate's types as objects, with their methods, if the type has a public name. A function can return an
`Option` of one. Scripts loop over one as with bindings, if each entry is one value or a pair of single values that the library can give; otherwise the line of
the type says why not. A type parameter without a default is what the script chooses, as with bindings, so containers such as a `BTreeMap` are in it. A
function cannot take an `Option` of such a value. A function that only takes a value, as `std.mem.drop` does, takes any, as with bindings: an
object is gone for the script then, and freed if the function drops it. A panic in its destructor does not reach the script. Such a function cannot also take a value that the library checks, such as an
`Option<u32>`, nor can it be one of several signatures. Before a call that makes one of Rust's containers grow, the module
asks for memory as the bindings do.
A function can give two results, also of a pair that can be missing, and take and give a 64-bit integer that can be missing. The values of
pairs in each other are each a result, as with bindings, up to 8. Objects, and an `Option` of one, can be among them. A pair that ends with an
`Option` of a pair inside another pair is not there, such as `(u32, Option<(u32, u32)>)`: its `None` is one `nil` in place of two results. Such
a module needs a `neoc` that knows these kinds, and an older one refuses it. One with 4 results or more, or with an object among several, needs
a newer `neoc` than one with 2 or 3 results without. A function with several signatures gives up those with an object among several results
first, so that such a result takes no signature that the module had before. Where Rust's caller could
pass a number or a text, the module converts neither into the other, so `std.cmp.max(10, 9)` is an error. A function that takes only a text in
Rust takes a number too, as with bindings:

    module-bindgen --native generated shop

An `async fn` is in it too, if the package turns on the feature `async` of `neoc-module`. The script waits for it as with bindings, and its
other tasks go on meanwhile. The library waits for the future on a thread of `neoc`, so such a function cannot give an object, which stays on
the thread of the script.

Nor is one in it whose future is not `Send`: the library runs a future on another thread than the script's. An author whose `async fn` uses
state of its thread, such as a `thread_local!`, has it hold a value across an `await` that is not `Send`:

    struct OnItsThread(PhantomData<*const ()>);
    impl Drop for OnItsThread {
        fn drop(&mut self) {}
    }

    pub async fn sold() -> u32 {
        let _on_its_thread = OnItsThread(PhantomData);
        std::future::ready(()).await;
        SOLD.get()
    }

The empty `Drop` keeps the value to the end of the function, and a function without any `await` needs one as above, or its future holds
nothing. **The bindgen cannot find such state itself:** a function that uses it and has a `Send` future is in the module, and does not find
there what the thread of the script has. [How that works](../decisions/2026-12-29-run-async-functions-of-a-crate-in-native-modules.md).

<a id="leave-out-functions"></a>The package can leave out functions, also constructors and methods, and loops over a type. Its `Cargo.toml` names each by its path in the
report, with a reason:

    [package.metadata.module-bindgen.functions-left-out]
    "shop::exit" = "it would lose what the script has printed"

    [package.metadata.module-bindgen.loops-left-out]
    "shop::Receiver" = "it could wait for ever"

They are not in the library, nor in `native.luau`, and the report has the reason. A function that a type alias offers under a second path is gone there
too. An entry that matches nothing on one of the systems is an error, and nothing is written. If only some systems have the function, the entry names them, and the path
that another system has for it needs an entry of its own:

    "shop::drive" = { reason = "scripts have no drives", only-on = ["windows"] }

[How that works](../decisions/2026-12-30-let-a-package-leave-out-generated-functions.md).

With `--target`, once for each system, one module is for those systems, such as for Linux and Windows:

    module-bindgen --native generated --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc shop

rustc needs the std of each, which `rustup target add` installs. For a system other than the one you run it on, it needs
no C++ compiler, since nothing is linked. The plans become one, as for std below: `native.rs` has a `#[cfg(..)]` where the
systems differ, and a name that only some have, also a method, is on the others a function whose call is an error that says where it is.
`native.md` ends with each signature that the bindings have and the module has not, with the reason, after how many there
are and what they would need.

All of them take the name that the package has for the crate. `std`, `core` and `alloc` are always there. If the package calls another crate `core`,
only that one gets a report under this name, and so with `alloc`. The package must have the Rust version of our `rust-toolchain.toml`. It must not
rename `luau-vm`, and must not call another crate `std`, because the bindings use both names. Without `--target`,
what it prints and writes is about the system on which you run it.

These are two programs. `module-bindgen` has cargo build the package, which also runs its build script and macros, and
[asks cargo](../decisions/2026-12-24-ask-cargo-for-its-build-plan.md) which crates the package uses, where they are, and which rustc it takes. Then it
starts `module-bindgen-driver`, which links rustc, and tells it where rustc's libraries are. The driver also works without cargo: what follows the
name of the crate is for rustc, which must find the crate, `luau_vm`, and those that they use. Started by hand, it gets rustc's libraries from rustup:

    rustup run VERSION module-bindgen-driver shop --extern=shop=SHOP_RLIB --extern=luau_vm=LUAU_VM_RLIB -Ldependency=FOLDER

The version is the one of our `rust-toolchain.toml`. Here, both crates are `.rlib` files. `-Ldependency` is there once for each folder with crates
that they use.

A line of the report says one of these:

- **a table**: a module or a type, with what is inside. If nothing there is for scripts, the name is refused in the bindings. For a type, the line
  also says what [a loop over a value](#values-that-scripts-hold) gives, or why there is none although Rust has one.
- **offered as** a signature: a script can call the function. There is one signature for each choice of types that fits. If the function can fail, its
  error must implement `Error`. A script gets a code, and what the error displays as the message. The code comes from [the same
  rule](../decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md) for every crate, so to implement `luau-vm`'s `ErrorCode` changes nothing.
  An `async fn` is offered with what it gives in the end: the script waits for that, and its other tasks go on meanwhile.
  If the function gives an `Option`, a script gets what is inside or, for `None`, a single `nil`. For a pair it gets the results of the first part
  and then those of the second: two for `(u32, bool)`, and three for `((u32, u32), bool)`. For an `Option` of a pair, two variables are both
  `nil` after a `None`, and the first one says whether there is any.
  If it takes an `Option`, a script can pass `nil`, or leave the argument out if all behind it are left out too. Bindings do not take an object in
  an `Option` yet. A list can be `Vec<&str>` or `Vec<&[u8]>`, for a table of texts. For a `Vec<T>` where the caller chooses `T`, a script passes
  such a table or a `Vec` that it holds, which the function takes. Several such lists of one `T` are all tables or all a `Vec`.
  If the result or any other argument is a container with `T` in it, a script can only pass a `Vec` that it holds.
  A text that the function borrows is copied for the script. If there is too little memory for that, the script gets an error.
  In the report of a native module, a line below it names each signature that only bindings have, and why.
- **not available**, and one reason. There can be more. Some of them are for the author of the crate:
  - "a module or a type has the same path": a Luau table has one place for a function and a module. The function needs another path.
  - "the crate has no name for the type that it is in": as in `impl dyn Shape`, or for what core adds to slices.
  - "it gives `Option<Option<u32>>`", as an example of a result that a script cannot have. These are more of them:
    - an `Option` of `()`, or of a pair that starts with `()` or an `Option`: a script could not tell `None` from what is inside.
    - `(Option<(u32, bool)>, u32)`: with `None`, the last number would come second.
    - a pair with `()` in it: there is no result that could have its place.
    - `(u32, u32, u32)`: only pairs are for scripts, so `((u32, u32), u32)` gives three results.
  - "it gives more than 8 results": as with pairs of pairs of pairs of pairs.
  - "a call does not meet its conditions for lifetimes": as with an argument `&'static str`. A script's text only lives for the call.
    A function can return one.
  - "it aborts the program": the bindgen knows this of `std::process::abort` and `std::alloc::handle_alloc_error`. A function that calls one of
    them is still offered, because a compiled crate does not say so. `std::process::exit` is offered too. A second `Module` can refuse them, as
    described below.
  - "it aborts the program if there is too little memory, and `try_reserve` fails instead": such as `with_capacity`, `reserve` or `resize` of a
    type of Rust's own that has a `try_reserve`. In Rust, an allocation that fails ends the program. Others that allocate as much as a script says are
    still offered, such as those of other crates.
  - "rustc refuses it: its path leads to another item": as with a function `Shape::Circle` of an enum with a variant `Circle(f64)`. Rust calls the
    variant.
  - "it is async, and its caller chooses types": a function around it that has chosen them can be offered.
  - "a compiled crate does not say whether its `extern crate` is hidden": a `pub use` does say it. So what `alloc` offers is there with
    `pub extern crate alloc as inner;` and `pub use inner as alloc;`. For a crate that the package uses, `pub use other_crate;` is enough
    from edition 2018 on.
  - "a compiled crate does not say whether its `extern` block is hidden": a function around the one in the block can be offered.

An item has one line, under its best path: first one that is in stable Rust and does not come from an `extern crate`, then the one with the fewest
names, then the first in the alphabet. A function gets the best of its paths that no table in the report has. If tables have them all, it is listed
under its best path and is not available. A module is one table, so what is inside gets no more paths from other names of the module. Different items
can have the same path. Then each has a line. `S::convert` can only be one function in Luau, so if `S<u8>` and `S<u16>` each have one, neither is
available there, but an alias such as `type Byte = S<u8>` gives one of them a path of its own.

Only what is inside a type can have more lines: one under each alias of the type that is a table. An alias is a table if its type comes from the
same crate, and either only aliases lead to that type, as they always do to `dyn Shape`, or the alias chooses a type parameter, as
`type Byte = Wrapper<u8>` does.

Names stay as they are in Rust. One that Luau does not take after a dot, such as `end`, is written `module["end"]`, and the report says so.

These have no line:

- what is `#[doc(hidden)]`, also where a `pub use` gives it another name. It has a line if the attribute is on an `extern crate` or on a whole
  `extern` block, because a compiled crate does not say so. A `pub use` of such a crate counts as shown
- a name that two `*` bring for different items of one namespace: types and modules, values such as functions, or macros. Rust does not take it
- what an `impl` of a trait gives to a type
- what is inside any other alias, such as `type Old = New`, or a crate's own `type Result<T> = std::result::Result<T, Error>`

The bindings are a file of Rust source with one `luau_vm::Module` for the crate, and one inside it for each table.

- To read a name that is not available is an error with the reason from the report, as in "transmute is not available: it is unsafe". Other names
  are `nil`, as in any table. What is inside a refused name, or in a type without a name, a script cannot even ask for.
- If Rust lets the caller choose a type, what the script passes decides: a number, or a text.
  A function that gets this type only in an `Option` can leave it open. An example is `fn or_default<T: Default>(value: Option<T>) -> T`: for `nil` it
  could return the number 0 or an empty text, and nothing says which. So it is refused, unless rustc only accepts one of the types.
  If the result has the same type in Luau for each choice, as in `fn is_there<T>(value: Option<T>) -> bool`, the function is offered, and `nil` stands
  for the first choice.
- A program can change the module. It passes a second `Module` with the same name behind it, whose functions take the place of the generated ones, and
  which can refuse some. The types do not know of that.
- The provider of a native package decides which functions it offers. Functions that the package [leaves out](#leave-out-functions) are absent from the
  generated types too. For example, neoc-std leaves out `thread.park`.

## Values that scripts hold

A script can hold a value of any struct, enum or union without const or lifetime parameters, such as `Basket`, `Duration` or `BTreeMap`. A function
can give one, take one for itself as `Basket`, or use it as `&Basket` or `&mut Basket`. `String` is a text in scripts and no such value, so `&String`
and `&mut String` are not available. Nor are types without a fixed size, such as `Path`.

A program that offers such values needs the allocator of `luau-vm`. Luau's collector does not see the memory of Rust values, so without it, those
that a script has thrown away can pile up until memory runs out:

    #[global_allocator]
    static ALLOCATOR: luau_vm::CountingAllocator = luau_vm::CountingAllocator;

The library of a native module has an allocator of its own. `native.rs` installs the one of `neoc-module`, with which the library
[says how much it holds](../decisions/2026-12-30-count-what-native-libraries-hold.md), so `neoc` collects its values in time too. A program has one global allocator, so
if the crate or one that it uses installs one itself, `native.rs` leaves this out, and `native.md` says so. To count all the same, that crate wraps its own in `neoc_module::Counting`.

The tool sees the crates as a debug build has them. If a crate has its allocator, or other items, only in release builds, use `--release`:

    module-bindgen --native generated --release shop

Without it, the release build of such a library can fail, because rustc finds two global allocators.

- What the type has inside are its methods: `basket:count()` is `shop.Basket.count(basket)`. The bindings of a crate bring them for its own
  types and for those that it passes on with `pub use`. If `shop` has functions with `Duration` but does not pass it on, a `Duration` from it has
  no methods until a script loads bindings in the same program that bring them, such as those of std.
- A type parameter without a default is always [one type](../decisions/2026-12-23-compile-containers-for-one-type-of-value.md), `luau-vm`'s `Item`: a
  number, a text, a boolean, a `u64` or an `i64`, each time what the script passes. A type parameter with a default always has its default, such as
  the hasher of a `HashMap`. So one `BTreeMap` can have all kinds of `Item`, and `BTreeMap<u32, u32>` is another type, which no script can hold.
- If a function orders or hashes an argument, as a map does with its keys, NaN is an error there. One that is already in a container comes after all
  other numbers. For a function that only asks whether two are equal, such as `VecDeque::contains`, NaN is equal to itself.
- If there is no memory for what a function does with the values of a script, the script gets the error `not enough memory`. This holds for what
  Rust's own functions add to a container, as `BTreeMap.insert` does, for all of another one that they append, and for small parts, as of `Rc.new`
  or `Sender.send`. A function of another crate finds its arguments as they were. If it needs more than a few small parts at once, it can still end
  the program then, as in any Rust program.
- What Rust documents as a panic, such as `Vec.remove` with an index that is not there, is an error in the script too. Rust also shows it on stderr.
- These are not available: a type that demands more than `Item` has, as `Holder<T: Copy>` does, and one with parameters for which neither this crate
  nor Rust itself has a public name of its own. An alias for one choice of the parameters, such as `type Clock = hidden::Clock<u8>`, is no such name.
- To the checker too, a type is the same one in the files of all crates, whatever name each of them has for it, with two exceptions:
  - if a crate uses two versions of another one, their types get an id that the files of others do not have.
  - a type that each system defines somewhere else is only the same one in the files of two crates if both have it on the same systems.
- Between crates, there are three mistakes that the checker does not find, and that are errors when the script runs:
  - a method that does not exist, or a wrong use of one, on a value whose type is from another crate than the function that gave it. An example is
    `local age = shop.age()`, a `Duration` of std, and then `age:refuel()`. Only the file of the type's own crate says what its methods are.
  - with Luau's new solver, a variable of the wrong type between two crates, as in `local opened = shop.opened()`, which gives an `Instant`, and
    then `std.thread.sleep(opened)`, which takes a `Duration`. This solver finds no difference between a type with methods and one that may have any.
  - a value of one version of a crate for a function that takes another version, if the two functions are in the files of two crates that each know
    only one version. A file has no id for the only version, since the id changes with how the crate was built.
- `for name, count in stock do` loops over a value if Rust can loop over a reference to it, as in `for (name, count) in &stock`. It is [Rust's own
  iterator](../decisions/2026-12-25-loop-over-rust-values-with-rusts-iterators.md), so a map with an order keeps it.
  - The script gets copies. The first or only result of a step must not be an `Option`, since Luau ends a loop at `nil`.
  - During a loop, the script can use the value where a function takes a reference to it. A function that changes or takes it ends all loops over
    it, and the next step is an error that names the function. What else a loop does, such as `break`, ends nothing.
  - A package can [leave out a loop](#leave-out-functions), such as one over a `Receiver`, which could wait for ever.
- A function that takes a value leaves the script nothing of it: to use it again is an error that names this function. If the type is `Copy`, the
  function gets a copy, as in Rust.
- The file of Luau types exports a type for each Rust type whose values scripts can hold, for a script to name, as in `basket: shop.Basket`.
  Its name comes from the path:
  - the public one in the crate, as in `time_Duration` for `std::time::Duration`, also if another crate defines it: with
    `pub use std::time::Duration as Age`, it is `shop.Age`
  - without one, the path that rustc prints for it: `std_time_Duration`, though `core` defines it
  - what Luau has no letter for becomes `_`, as in `Gr__e` for `Größe`
  - there is a `_` behind it in each of these cases: the name has no capital letter, as in `held_number_` for `held::number`, it ends in
    `Functions`, or another type has it already
- A type with parameters has them in Luau too: `local ages: std.collections_BTreeMap<string, number> = std.collections.BTreeMap.new()`. Without a type
  at the variable, the types of the key and the value are `any`, since nothing in `new()` says what they are. For a script it is best to call the
  methods on the value: the ones in the table of the module, as in `BTreeMap.insert(ages, "pear", 3)`, are there too, but take and give `any`.
  If two types lead back to each other, the one with parameters is `any` where the other one gives it.
- What a script puts into a container has to be a boolean, a number, a text, a `u64` or an `i64`. If nothing says what is in it, as after `new()`, the
  checker takes anything, and what does not fit is an error when the script runs.
- Luau's old solver reports mistakes in correct scripts that use such a type, so these scripts need the new one. `luau-analyze` takes it unless told
  otherwise. For all other types, both are fine.

If a function gives a reference, a script gets a copy of a number, a text or what else Rust copies. Everything else that borrows from a value is not
available yet, such as a `&Fruit` that Rust cannot copy, or the iterator of `map.keys()`.

## Rust's standard library

[neoc-std](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std) makes the packages of std with this tool, and has the generated files. For the
tool, std is a crate like any other: `std`, `core` and `alloc` are always there, and need no line in a `Cargo.toml`.

Here, `crates/orchard-native` is the generated package that the tests use, for Linux, Windows and macOS. Its files are
[committed](../decisions/2026-12-23-commit-the-generated-std-module.md). A test makes them again and fails if anything but the line endings differs. After a
change that is meant, this writes the new ones:

    ACCEPT=1 cargo test --package module-bindgen --test committed

The same test makes a native module of std for all systems, builds its source, and keeps none of it. What a change of the bindgen does to the files of
neoc-std shows only there, once it uses the new version.

## The Luau types

The Luau types are a file for Luau's checker and for editors, which find it through `require`: [set one up](http://pages.beluga-sirius.net/neoc2-docs-9678d1/use-an-editor.html). A native
package brings its own, as `native.luau`. For bindings that your own program offers, do it by hand: save the file as `rust/shop.luau`, and have this in `.luaurc`:

    { "aliases": { "rust": "./rust" } }

The checker and the editor then know what `local shop = require("@rust/shop")` gives. The file is only for them: a script that runs gets its
functions from the program that offers them, and nothing from here.

- They have every function that the report offers, under the same path, and nothing else. The table of a module or a type is
  only in there if it has one inside, or if scripts can loop over the type. The file still exports every type whose values scripts can hold.
- If Rust lets the caller choose a type, the function has all its signatures, as in `((value: number) -> string) & ((value: string) -> string)`.
- What can be `nil` has a `?`, as in `number?`.
- Luau's checker does not know the system. So if a function gives a number on one and an integer on another, its result is `number | i64`, and the
  documentation says which is where. No result is `nil` then, as in `nil | string`. If the number of
  results differs in another way, it is `...any`, because Luau has no type for that.
- A parameter that is an integer on one system and a number on another is a number, which both take. If a function takes something else on another
  system, it has a signature for each, and the documentation says which is where. Luau's checker takes the first one that fits. So if a script can
  pass the same to several, as with `nil` for `number?` and `string?`, each of them gives what any of them does, such as `number | string`.
- `u64` and `i64` are types of their own, as in a script. A parameter takes a number too, which must be whole and in range when the script runs. The
  checker sees a table with a metatable there, so it does not report `#count`, which is an error in a script. It does not know `u64` and `i64` as
  results of `typeof` either, so cast the result before you compare it: `(typeof(count) :: string) == "u64"`.
- The names of parameters come from the crate. One that Luau does not take, such as `end`, is left out.
- A type parameter has the name that the crate has for it. If the file has a type with that name, as `Value`, it gets a `_` behind it, so that Luau
  does not read the type as the parameter.
- The documentation is the crate's own, in front of the function, module or type. Below that of a function that can fail is the code of its error,
  since Luau's types have no word for errors. What a `pub use` adds to the documentation is left out, and so is that of Rust's primitive types.
- Luau reports most in a script with `--!strict`, or in a project that sets it in `.luaurc`. Without it, even a wrong name can pass. Both
  of Luau's solvers take the file, but [some types need the new one](#values-that-scripts-hold).

The design follows these decisions: [who decides](../decisions/2026-12-24-ask-rustc-what-a-crate-offers.md), [objects and what they
lend](../decisions/2026-12-23-let-use-of-an-object-end-its-loans.md), [containers
and keys](../decisions/2026-12-23-compile-containers-for-one-type-of-value.md), [64-bit
integers](../decisions/2026-12-23-give-64-bit-integers-types-of-their-own.md), [error
codes](../decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md), [generated
source](../decisions/2026-12-23-commit-the-generated-std-module.md) and [packages with
their types](../decisions/2026-12-23-install-modules-as-packages.md).

## Next

What borrows from an object, such as the iterator that `map.keys()` gives

## Later

- Other crates, a developer's own included, which scripts get as [packages](features/009-install-packages.feature)
- Examples in Luau that take the place of a crate's Rust examples
- Functions that take a function, such as `BTreeMap::retain`
- Containers that hold tables, functions and objects
- 128-bit integers
