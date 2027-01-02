# Native modules with cargo

A Rust developer makes a library for `neoc` as they make any other: a cargo project, and `cargo build`. What comes out is a native module with its Luau types, which a script can load
at once. It is the experience of [napi-rs](https://napi.rs/) for Node.js and [PyO3](https://pyo3.rs/) for Python.

This is the target. Functions of one's own work, as in [an example](../examples/shop), and so do whole crates. What is marked **not yet** is missing. [A prototype](../prototypes/cargo-native-modules/README.md) came first, and has the list of bugs.

## What an author can count on

1. **Cargo is enough.** `cargo build`, `cargo build --release` and `cargo build --target ..` do all of it. No other program is installed, and none is started by hand.
2. **The library and its types come together**, from one build, and always agree.
3. **Functions of one's own and a whole crate go the same way**, and can be in one library.
4. **Nobody writes Luau types, or a list of functions, by hand.**
5. **Nothing is missing in silence.** What cannot be offered is an error at that place, or in the report of an exported crate.
6. **It works for another system**, without running anything that was built for it.

## Start a project

`Cargo.toml`:

```toml
[package]
name = "shop"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[build-dependencies]
neoc-build = { git = "https://github.com/flying-dice/neoc2" }

[dependencies]
neoc-module = { git = "https://github.com/flying-dice/neoc2" }
```

`build.rs`:

```rust
fn main() {
    neoc_build::setup();
}
```

`src/lib.rs`:

```rust
#[neoc_module::module]
mod shop {
    /// The first word of a text.
    pub fn first_word(text: &str) -> Option<&str> {
        text.split_whitespace().next()
    }

    /// Reads a whole file.
    pub fn read(path: &str) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }
}
```

Then:

```bash
cargo build
```

That writes:

```text
target/debug/neoc/shop/native.luau
target/debug/neoc/shop/native.library  (where cargo has put the library)
```

An installed package has the library itself there, as `native.so`, `native.dylib` or `native.dll`.

`native.luau` has the types, with the author's documentation:

```luau
--- The first word of a text.
first_word: (text: string) -> string?,
--- Reads a whole file.
read: (path: string) -> string,
```

A script can load the folder from there, while the author works on it:

```luau
local shop = require("./target/debug/neoc/shop/native")

print(shop.first_word("red pears")) -- red

local ok, problem = pcall(shop.read, "missing")
print(problem.code) -- not_found
```

```bash
neoc --allow shop main.luau
```

Where `CARGO_TARGET_DIR` is set, as in the [dev container](../.devcontainer/README.md) of this repository, cargo builds into that folder. `cargo build --target-dir target` builds into the project's own all the same.

## What a function can take and give

| Rust | Luau |
|---|---|
| `bool` | `boolean` |
| `f64`, and whole numbers of up to 32 bits, `usize` and `isize` | `number` |
| `u64`, `i64` | `u64`, `i64`. An argument can also be a whole `number` |
| `&str`, `String`, `&[u8]`, `Vec<u8>` | `string` |
| `Cow<str>`, as a result | `string`, **not yet** |
| `Vec<String>`, `Vec<&str>`, and of bytes | `{string}` |
| `Option<T>` | `T?`, and a last argument can be left out |
| `(A, B)`, as a result, up to 8 | two results |
| `pub mod` in the module | a table with its functions |
| `Result<T, E>` | `T`, or an error with a `code` and a `message` |
| a type of the exported crate | an object with its methods |
| a type of one's own | an object with its methods: **not yet** |
| `async fn` | the script waits, and its other tasks go on: **not yet** |

A panic is an error for the script, and does not end the program. That needs `panic = "unwind"`, which is what cargo uses unless a profile says otherwise. With `"abort"`, the build fails and says so.

The `code` of an error is the one that it has as a `neoc_module::ErrorCode`. Without that it is the name of its `kind()`, or else [of its type](../decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md).
An error needs a message, so it implements `Display`. One that can be anything, such as a `String` or a `Box<dyn Error>`, has the code `error`.

Anything else that is `pub` is an error of the compiler at its place. What only the library uses is private or `pub(crate)`.
So is an `extern "C"` function, because a panic in one would end the program.
So is a macro that is called in the module, as the attribute does not see what it makes. Call it outside of the module:

```text
error: scripts have no type for this. If it is another name for one that they have, write that one
 --> src/lib.rs:4:34
  |
4 |         pub fn to_text(&self) -> std::time::Duration {
  |                                  ^^^^^^^^^^^^^^^^^^^
```

## Export a whole crate

An author need not write a function for each that exists already. This is all of `std`:

```toml
[package.metadata.neoc]
export = "std"
```

Another crate also is a dependency, with the features that the author wants:

```toml
[package.metadata.neoc]
export = "uuid"

[dependencies]
neoc-module = { git = "https://github.com/flying-dice/neoc2" }
uuid = { version = "1", features = ["v4"] }
```

With nothing to add, `src/lib.rs` is one line:

```rust
neoc_module::export_crate!();
```

The build script has [`module-bindgen`](MODULE-BINDGEN.md) plan the crate, which asks rustc what is in it. No macro could: it only sees the text that it is given. So an exported
crate needs the version of Rust that the bindgen was made for, and the project says so in `rust-toolchain.toml`:

```toml
[toolchain]
channel = "1.100.0"
components = ["rustc-dev", "llvm-tools"]
```

A library without an exported crate needs neither.

The first build of a project also builds the bindgen, in `target/neoc-build`, which takes about a minute. Later builds only plan again if the settings of the project change, a crate that it has by
its `path`, or an environment variable that the build script of a crate reads.

`neoc-module` needs `features = ["async"]` for the `async fn`s of a crate. Without it, `native.md` lists them as left out.

To export `tokio`, give it the features `rt`, `sync` and `time` in `dependencies`, which planning turns on. Without them, the build stops and says so.

Cargo tells no build script about a feature of a dependency that is only on the command line, as in `cargo build --features shop/sale`. Scripts do not get what that adds. Give the project a feature
for it, as in `sale = ["shop/sale"]`, and build with `--features sale`.

Next to the other two files is `native.md` then: every public item, and for each that scripts do not get, why not. `[package.metadata.module-bindgen]` can
[leave out](MODULE-BINDGEN.md#leave-out-functions) functions, as now.

## Add to an exported crate

What a crate cannot give to scripts as it is, the author writes in the same library. An `impl` of one of its types adds methods, and a function goes to the top:

```rust
#[neoc_module::module]
mod extra {
    impl regex::Regex {
        /// The first match.
        pub fn find<'t>(&self, text: &'t str) -> Option<&'t str> {
            self.find(text).map(|found| found.as_str())
        }

        /// Ignores the case of letters.
        pub fn ignoring_case(pattern: &str) -> Result<regex::Regex, regex::Error> {
            regex::RegexBuilder::new(pattern).case_insensitive(true).build()
        }
    }

    /// Whether the pattern matches, without a `Regex` to keep.
    pub fn matches(pattern: &str, text: &str) -> Result<bool, regex::Error> {
        Ok(regex::Regex::new(pattern)?.is_match(text))
    }
}
```

A script cannot tell who wrote which:

```luau
local re = regex.Regex.new("(\\w+)@(\\w+)")
print(re:find("to ada@home now")) -- ada@home, by hand
print(re:is_match("a@b"))         -- true, from the crate
```

- **The author's function wins** over one of the crate with the same name, in the library and in the types. Without a `self`, it also takes the place of a method.
- `self.find(..)` in such a method is Rust's own `find`, not the method itself. Where the two do not both take `&self`, `regex::Regex::find(self, ..)` is always Rust's.
- A type is named by its path from the crate, as in `regex::bytes::Regex`, or as the `use` items of the module say. Another name is an error.
- A value of a type that Rust copies, such as `Duration`, stays with the script also if the function takes `self`. Any other is gone for the script then.
- A `pub mod` with the name of one in the crate adds to it.
- The module replaces the line `neoc_module::export_crate!();`.

## Build for other systems

As with any Rust project: the target, and a linker for it.

```toml
# .cargo/config.toml
[target.aarch64-unknown-linux-gnu]
linker = "aarch64-linux-gnu-gcc"
```

```bash
rustup target add aarch64-unknown-linux-gnu
```

```bash
cargo build --release --target aarch64-unknown-linux-gnu
```

The types are written without running anything that was built. The module is in `target/aarch64-unknown-linux-gnu/release/neoc/shop/`. The types say what that system has, and not what the one has on which it is built.

**Not yet:** one `native.luau` for several systems, as `module-bindgen --target A --target B` writes now. With one build for each system, something has to join them.

## Publish it

**Not yet.** [`neoc package build` and `publish`](features/036-publish-a-package.feature) take the output of cargo as it is. The author writes `loom.config.luau` and no `native.luau`.
This is a step after the build. Nobody needs it to make or try a module.

## Done when

- [ ] A new project with the three files above builds on Linux, macOS and Windows, and a script loads the result.
- [ ] It builds for each of the six systems in `rust-toolchain.toml`, from one of them.
- [ ] A change to `src/lib.rs` or `Cargo.toml` changes both files, and a build without a change does nothing.
- [x] `std` and a crate from crates.io can be exported, and added to.
- [x] Everything that the attribute cannot offer is an error that says where and why.
- [ ] The bugs P1 to P13 of [the prototype](../prototypes/cargo-native-modules/README.md#bugs-of-the-prototype) each have a test.
- [ ] Of the gaps B1 to B9, each is closed, or a document says why it stays.

## Open questions

- **How much of `std`** should scripts see by default?
