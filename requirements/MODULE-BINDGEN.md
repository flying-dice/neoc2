# Module bindgen

Turns a Rust crate into a Luau module. Scripts get the crate's functions and types under their Rust names, and whoever writes the scripts needs no
Rust.

It is a build tool: neither `neoc` nor `luau-vm` depends on it.

## One process for every crate

A crate goes in. Rustdoc describes it, the bindgen makes one plan from that, and everything that comes out is printed from the plan:

- **the bindings**: Rust source that connects each function to `luau-vm`, without `unsafe`
- **the Luau types**: what the checker and editors know about the module, with the crate's own documentation
- **the report**: every public item of the crate, either offered, or refused with the reason

Rust's standard library is the first crate. What is offered may not depend on that, on the name of a crate, or on who wrote it: a developer who wants
to offer functions of their own puts them into a crate, and it goes the same way.

## What a script can count on

- Nothing is missing in silence. Reading a name that is refused is already an error, with the reason. The types leave it out, and so does a loop over
  the module.
- The module and its types list the same functions, with the same arguments and results.
- Memory is always safe, also when a script changes a map in the middle of a loop over it, or uses a value that is gone.
- Whole numbers of 64 bits keep every digit.

## Now

The plan and [the report](features/010-see-what-scripts-get-of-a-crate.feature). In a checkout of this repository, this installs the program:

    cargo install --locked --path crates/module-bindgen

In the folder of a crate `shop`, with the Rust version of `rust-toolchain.toml`, Bash prints its report with:

    RUSTC_BOOTSTRAP=1 cargo rustdoc -- -Zunstable-options --output-format json
    cargo build
    module-bindgen target/doc/shop.json -- --extern shop=target/debug/libshop.rlib $(printf -- '-L %s ' target/debug/build/*/*/out)

rustdoc describes the crate. The bindgen's rules read the signatures and propose calls, and rustc compiles all of them at once. What follows `--` is
for rustc, which must find the crate and those that it uses. `$(printf ..)` gives it the folder of each compiled dependency, since cargo 1.100 has no
`deps` folder for all of them. A crate without dependencies does not need that.

`cargo build` comes last, also after `cargo rustdoc -p OTHER`: some build scripts, such as that of `thiserror`, look at `RUSTC_BOOTSTRAP`, so with it
cargo builds their crates again, and what was built before no longer fits.

For another target, every command names it. The macros that the crate uses are still in `target/debug`, since they run on this computer:

    T=aarch64-apple-darwin
    RUSTC_BOOTSTRAP=1 cargo rustdoc --target $T -- -Zunstable-options --output-format json
    cargo build --target $T
    module-bindgen target/$T/doc/shop.json -- --target $T --extern shop=target/$T/debug/libshop.rlib \
        $(printf -- '-L %s ' target/{$T/,}debug/build/*/*/out)

The crate, its files and these arguments are the developer's own, and the bindgen trusts them as `cargo build` does, which runs code of the crate. It
refuses a file that it cannot work with, such as a damaged one or one of another version. It also refuses a crate called `std`, `core` or `alloc` that
is not Rust's own.

- **offered**: a script can use it. A module or a type is a table with what is offered inside. For a function, rustc has compiled the call, with what
  `luau-vm` takes and gives today. Where the caller chooses a type, there is one signature for each choice of `f64` and `&str` that rustc accepts. A
  check that a generic function makes with `const { assert!(..) }` only runs when the bindings are built.
- **not available yet**: the report says what neoc has to learn first, as far as the signature shows, and counts what one more thing would bring.
  A script only sees an object as a whole. So fixed types inside one add nothing, as in `Vec<bool>`. What is not fixed counts, such as `T` in
  `Vec<(bool, T)>`. The signatures of a trait's methods are not looked at.
- **not available**: neoc cannot offer it with this version of Rust and the calls that it makes, whatever it learns. It needs unsafe code, Rust
  source, an unstable feature or a value of the type `!`, or rustc refuses the call, and then the report has rustc's reason.

Three of the reasons are for you:

- "rustdoc's JSON, as it was given, says too little about it". It can be one of these:
  - It comes from another crate, or uses a type alias of one, such as `io::Result`. `cargo rustdoc -p OTHER -- ..` writes the file of that crate,
    which goes after the first.
  - It uses a private type. With `--document-private-items`, rustdoc describes that too, and the report can say more.
  - It uses a `#[doc(hidden)]` type or one inside a hidden module, or it is `pub use` of something inside a hidden module or enum. With
    `--document-hidden-items`, rustdoc describes that too.
  - It comes from a crate of which two versions are used. A file can have the version of its own crate, but not of those that it takes items from. So
    no file helps, and two files of one crate are refused.
  - It is `pub extern crate` of a crate that `--extern` gave another name. That name is all that rustdoc tells, so no file helps.
  - It uses a type of several hundred parts. No file helps.
- "another item has the same path": a Luau table has one place for a function and a module or a type. The function needs another path.
  If it has one, that path has a line of its own.
- "the compiled crate does not have it": rustdoc describes it, but rustc does not find it. For what comes with another system or a feature, compile
  and describe the crate again, both with the same `--target` or `--features`. It can also be there for the documentation only, as with `#[cfg(doc)]`,
  or the compiled crate is of older sources than the description. Or something `#[doc(hidden)]` has the path of the module that it is in, and rustdoc
  does not tell.

After a path, `(only on ..)` has the conditions that the crate tells with `#[doc(cfg(..))]`, but not those of a private module, which rustdoc leaves
out. They decide nothing.

"rustc refuses it: type annotations needed" can be about a type with a default. Of `struct Config<S = u8>`, Rust source can call `<Config>::size()`.
The bindgen only asks for `Config::size()`, where Rust does not take the default.

A function can fail with a type that implements `Error`: a script gets a code, and what the error displays as the message.

What is inside a module or a type is listed once, under the best path to that. One that works comes before one that is unstable, and that before one
that rustc refuses. Of equal ones, the one with the fewest names is the best, and then the first in the alphabet.

If several modules offer an item, its line has a path through each of them that works as well. An item has one line for each different answer that its
paths have. Paths that do not work are only listed if none does. Different items with the same path have a line each, even if the lines are the same.

Names stay as they are in Rust. One that Luau does not take after a dot, such as `end`, is written `module["end"]`, and the report says so.

These have no line in the report:

- what is inside a type that only a type alias leads to: the line of the alias stands for all of it
- implementations of traits: what they give to a type comes with objects
- what rustdoc leaves out: `#[doc(hidden)]` items, methods in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw pointers
  of another one, such as `sort` and `to_vec`

The design follows these decisions: [how it decides](../decisions/2026-12-23-generate-modules-from-rustdoc.md), [objects and what they
lend](../decisions/2026-12-23-let-use-of-an-object-end-its-loans.md), [containers
and keys](../decisions/2026-12-23-compile-containers-for-one-type-of-value.md), [64-bit
integers](../decisions/2026-12-23-give-64-bit-integers-types-of-their-own.md), [error
codes](../decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md), [generated
source](../decisions/2026-12-23-commit-the-generated-std-module.md) and [packages with
their types](../decisions/2026-12-23-install-modules-as-packages.md).

## Next

[Rust's standard library](features/005-use-rusts-standard-library.feature), in this order:

1. `std.fs.read_to_string`: text in, text or an error out. Brings the bindings, which are printed from the plan.
2. What a script cannot use says so.
3. The types: Luau's checker finds a mistake before the script runs.
4. Objects, first those without type parameters, such as `Duration`, then `BTreeMap`.

## Later

- Other crates, a developer's own included, which scripts get as [packages](features/009-install-packages.feature)
- Functions that take a function, such as `BTreeMap::retain`
- Containers that hold tables, functions and objects
- 128-bit integers
