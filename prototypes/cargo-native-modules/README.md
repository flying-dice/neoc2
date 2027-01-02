# Prototype: native modules with plain cargo

A Rust project that `cargo build` turns into a native module for `neoc`, with its Luau types. No other program is installed or started by hand.
[What the experience should be](../../requirements/CARGO-NATIVE-MODULES.md) says where this is going, and
[the decision](../../decisions/2027-01-02-build-native-modules-with-cargo.md) why it is done this way.

It is here to be read, tried and taken apart. It is a workspace of its own, so neoc's builds and CI do not see it, and it has no automated tests.

| Folder | What it is |
|---|---|
| `neoc-build` | For a `build.rs`. Makes the output folder, and runs `module-bindgen` if a whole crate is exported |
| `neoc-rs` | What an author depends on. Passes on `neoc-module`, and has the conversion of errors |
| `neoc-rs-macros` | The attribute `module`. `lib.rs` is for functions of one's own, `extend.rs` adds them to an exported crate |
| `examples` | `shop` is written by hand. The others export a crate, and `regex`, `uuid`, `chrono` and `std` add to it |
| `scripts` | Luau scripts that use the examples. `gaps.luau` shows what does not work |

## Try it

In this folder, in a checkout with its submodules:

```bash
cargo build -p shop
```

```bash
cargo build
```

The first one takes seconds. The second builds `module-bindgen` and Luau too, and took about 5 minutes on 4 cores. The scripts look in `target` here, so add `--target-dir target` to both where `CARGO_TARGET_DIR` is set, as in the dev container.

Then, with a `neoc` of this repository:

```bash
neoc --allow-all scripts/mixed.luau
```

## How it works

1. `neoc_build::setup()` makes `target/[TRIPLE/]PROFILE/neoc/PACKAGE/`. It puts a link named `native.so`, `native.dylib` or `native.dll` there, to where cargo will put the library.
   No build script runs after linking, so the link comes before the file.
2. For `export = "regex"`, it writes a package `neoc-plan` into `OUT_DIR`, which depends on `regex` as the author's does, and on `luau-vm` and `neoc-module`. It runs
   `module-bindgen --native OUT_DIR --target TARGET regex` there. So the author's own package does not need `luau-vm`.
3. The attribute reads the signatures of the author's functions. Without an export, it writes `neoc_module::export!` and `native.luau` itself. With one, it adds them to
   the text of the generated `native.rs` and `native.luau`, and includes the result.
4. An `impl regex::Regex { .. }` in the module becomes a trait and an `impl` of it, since Rust has no inherent `impl` for a type of another crate.

Nothing loads the library to learn its types. That is why it works for other systems too.

## What was tested

With Rust 1.100.0 on x86-64 Linux, on 2027-01-02, by hand:

| Example | Offered by the bindgen | Used from a script | Built for ARM Linux | Built for Windows (`-gnu`) |
|---|---|---|---|---|
| `shop` | – | yes | yes | yes |
| `std` | 1,895 | yes | yes, before functions were added to it | not tried |
| `regex` | 52 | yes | yes | not tried |
| `chrono` | 216 | yes | not tried | not tried |
| `uuid` | 57 | yes | not tried | not tried |
| `url` | 33 | yes | not tried | not tried |

`semver` and `base64` were exported too, and worked. Nothing was run on ARM or Windows, and nothing was tried on macOS. Every `native.luau` of these passes
`luau-analyze` with both solvers. For `std`, `regex`, `chrono` and `uuid`, the names in the generated source were compared before and after adding functions: none was lost.

| Library | Debug | Release |
|---|---|---|
| `shop` | 11 MB | 0.5 MB |
| `regex` | 32 MB | 3.2 MB |
| `std` | 89 MB | 4.6 MB |

`native.luau` of `std` has 58,501 lines. A build after a change to `src/lib.rs` takes about 2 seconds for `std`.

## Observed bugs and gaps

Each was seen on 2027-01-02, unless it says that it follows from the code.

### What the bindgen leaves out

These come from the rules of `module-bindgen`, and matter most for whether an exported crate is of use. `scripts/gaps.luau` shows most of them. An author can now fill each by hand.

| # | Seen | Cause | Effect |
|---|---|---|---|
| B1 | `date:month()` is missing | "it belongs to a trait" | No `Datelike` in `chrono`, and no `Engine` in `base64`. 59 items of `chrono` |
| B2 | `tostring(id)` gives `Uuid: 0x…` | `Display` of a type is not used | A UUID cannot be shown, nor can any other value that is mostly its text |
| B3 | `regex:find(..)`, `captures`, `find_iter` and `split` are missing | The result borrows from an argument, as in `Option<Match<'_>>` | `regex` can only say whether something matches |
| B4 | `regex:replace(..)` is missing | It gives `Cow<'_, str>` | A text that could be copied, as `&str` is |
| B5 | `chrono.DateTime` is missing whole | `Item: TimeZone` does not hold, and `DateTime<FixedOffset>` has no type for scripts | No time zones, and no RFC 3339 |
| B6 | `url:set_port(..)` is missing | It fails with `()`, which is no `Error` | The same for `set_scheme`, `set_username`, `set_password` and `set_ip_host` |
| B7 | `uuid.Uuid.NAMESPACE_DNS` is `nil` | "scripts only get functions" | No constants, such as `base64::alphabet::STANDARD` |
| B8 | `base64.encode` is offered, and what replaces it is not | Nothing looks at `#[deprecated]` | Scripts get deprecated functions, such as `NaiveDate::from_ymd`, which panics for a wrong date |
| B9 | 1,183 of the 1,846 lines "offered as" in `expected-std.md` are in `std::primitive` | Everything that can be offered is | `UnsafeCell`, `Layout` and hundreds of methods of numbers hide what scripts want |

`module-bindgen` has these closed since, each with a test. Nothing above changes for the prototype itself.

- B4: `A script gets a copy of a text that the function may or may not have changed` in feature 015, and `an_author_adds_to_the_crate` in `crates/neoc-build/tests/exports.rs`
- B6: `A function that fails without an error says so` in feature 015, and `scripts_get_other_crates_and_more` in `exports.rs`
- B8: `They have the documentation of the crate, with its examples as they are` in feature 014. The types say that a function is deprecated and what
  to use instead. It stays there, since scripts may use it.

### Bugs of the prototype

`neoc-build` and the attribute of `neoc-module` have these closed, each with a test in `crates/neoc-build/tests/projects.rs` or `exports.rs`:

- P1: `what_cannot_be_offered_is_an_error_at_its_place`
- P2: `names_and_conditions_are_those_of_luau_and_of_rustc`
- P3: `names_and_conditions_are_those_of_luau_and_of_rustc`
- P4: `a_script_gets_every_kind_of_value`
- P5: `a_build_without_a_change_does_nothing`
- P6: `the_types_fit_the_library`
- P7: `the_library_counts_what_it_holds`
- P8: `an_error_has_the_code_of_its_kind_or_its_type`
- P9: `what_cannot_be_offered_is_an_error_at_its_place`, and for an exported crate `what_cannot_be_added_is_an_error_at_its_place`
- P10: `a_module_is_found_wherever_cargo_builds`
- P11: `an_author_adds_to_the_crate`
- P12: `a_module_is_found_wherever_cargo_builds`
- P13: `an_author_adds_to_the_crate`, and `a_name_is_what_the_module_says` in `neoc-module-macros`

All of the table is still true for the prototype itself.

| # | Seen | Should be |
|---|---|---|
| P1 | A `pub mod`, `pub const` or `pub struct` with an `impl` inside the attribute's module is left out without a word | Offered, or an error that names it. Nothing may be missing in silence |
| P2 | `#[cfg(windows)] pub fn` is still registered and still in the types on Linux, so the build fails | The attribute obeys `#[cfg]`, and types say which systems have the function |
| P3 | `pub fn end()` and `pub fn r#type()` give `end: () -> …` and `r#type: () -> …`, which is not Luau | The names and quoting of the bindgen: `["end"]`, and `type` without `r#` |
| P4 | `-> Option<(u32, u32)>` gives `(number, number)?` without an export, which is not Luau | `(number?, number?)`, as with an export |
| P5 | If `native.luau` is deleted from the output folder, `cargo build` does not write it again | It does. `build.rs` could name it in `rerun-if-changed` |
| P6 | After a failed build, the `native.luau` of the last good one stays | Written only with the library that it fits, or removed |
| P7 | A module without an export does not install `neoc_module::CountingAllocator` (follows from the code) | `neoc` sees what it holds, as with a generated one |
| P8 | The code of an error is `error`, unless it implements `ErrorCode` or comes from `std::io` | The rule of the bindgen: from `kind()`, else from the name of the type. [Decision](../../decisions/2026-12-23-take-the-code-of-an-error-from-its-kind.md) |
| P9 | After an error in the attribute, cargo also warns that the exported crate is an unused dependency | Only the error |
| P10 | `NEOC_TYPES` and the link are made when cargo runs `build.rs`, in cargo's folder, by its layout. The first version counted folders up from `OUT_DIR`, and was wrong for cargo 1.100 | A way that does not rely on the layout |
| P11 | `extend.rs` edits generated Rust and Luau as text, by indentation | The bindgen writes places for additions, or takes them into its plan |
| P12 | On Windows, the link needs developer mode or an administrator (follows from the code) | `neoc` also takes `libNAME.so` and `NAME.dll`, or the types say where the library is |
| P13 | `impl Regex` always means `regex::Regex`, even after `use regex::bytes::Regex` (follows from the code) | What Rust would take |

### Not there yet

- `async fn` and functions with type parameters. The attribute refuses them with an error.
- `u64` and `i64`, which are in exported crates, and types of the author's own, as objects with methods.
- `Vec` of anything but texts, and tables, which `neoc_module::Data` could be.
- A type alias in a signature. The attribute sees names and not types, so it refuses one.
- Methods for a type with parameters, such as `BTreeMap`.
- More than one attribute, or more than one exported crate, in a library.
- `neoc package build`. It wants a `native.luau` in the package or its folder `generated`, and the prototype writes one under `target`.
- Crates from a registry. `neoc-build` finds this checkout by its own path, and builds `module-bindgen` in it.

### Seen elsewhere in the repository

- `README.md` says that `crates/rust-std` is the module `@rust/std`. There is no such folder any more.
