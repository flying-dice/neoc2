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

The plan and [the report](features/010-see-what-scripts-get-of-a-crate.feature). `module-bindgen CRATE.json [OTHER.json ..]` prints the report
of the first crate, from what rustdoc wrote about it. The others are the crates that it takes items from, or whose types it uses,
in any order. No file says which version of a crate it describes: what comes from one of two versions is not available yet.

In a crate's folder, this makes its file, `target/doc/CRATE.json`. It needs the Rust version of `rust-toolchain.toml`:

    RUSTC_BOOTSTRAP=1 cargo rustdoc -- -Zunstable-options --output-format json --document-private-items

- **offered**: a script can call it with what `luau-vm` takes and gives today. Where the caller chooses a type, Rust has the last word.
- **not available yet**: the report says what neoc has to learn first, as far as the signature shows, and counts what one more thing would bring.
  The types inside an object and the signatures of a trait's methods are not looked at. Two reasons are for you: "another item has the same path"
  needs a path of its own, and "rustdoc's JSON, as it was given, says too little about it" mostly needs the file of the crate that it comes from.
- **not available**: no version of neoc can offer it with this version of Rust, which forbids it to scripts or has it only as unstable. In two rare
  cases that is not quite true. "Its caller must name a Rust type" is also said of `fn area<T>() where Meter: Unit<T>`, although Rust finds `T`
  itself if `Meter` implements `Unit` only once. And `[u8; N]` counts as a list whose length the caller must name.

A function can fail with a type that implements `Error`: a script gets a code and a message. The message comes from the type's `Error`
implementation, which must cover every choice of the type's own arguments, not only some.

An item is offered under a path that leads to nothing else, in Rust and in a Luau table. If a function and a module or a type share a path, the
function needs another one. After a `pub use other::*` whose file was not given, a name from a second `*` may be there twice, so it needs another
path or that file. Private items can hide or clash with a name too, but only `rustdoc --document-private-items` tells about them, and only
`--document-hidden-items` about hidden ones. No option tells about a private `use`. If one clashes, the binding does not compile.

What is inside a type that only a type alias leads to has no line of its own yet: the line of the alias stands for all of it.

Names stay as they are in Rust. One that Luau does not take after a dot, such as `end`, is written `module["end"]`, and the report says so.

What rustdoc leaves out is not in the report, and the report says what that is: `#[doc(hidden)]` items, which are not meant for others (with `rustdoc
--document-hidden-items` they are treated like the rest), methods in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw
pointers of another one, such as `sort` and `to_vec`. No option of rustdoc brings the last two.

An implementation of a trait has no name, so it is only counted. What it gives to a type comes with objects.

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
