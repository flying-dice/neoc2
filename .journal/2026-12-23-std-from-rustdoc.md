# 2026-12-23: what rustdoc and rustc say about std

Rust 1.100.0 in an isolate with 2 GB. The code is thrown away.

- **JSON for std works.** `cargo rustdoc -p std --features panic-unwind,backtrace -- -Zunstable-options --output-format json` in the folder of the
  `rust-src` component, with `RUSTC_BOOTSTRAP=1`; `core` and `alloc` without the features. Without them std fails: two `core`s. Rustup has ready JSON
  only for nightly.
- 69, 5 and 11 MB, 17 to 52 s for the three, 1.3 GB at most. `rust-src` and the shipped std carry the same commit. Same folder, same bytes; else only
  paths differ.
- **It says enough:** stability, `is_unsafe`, `target_feature`, `doc(cfg(..))`, bounds, lifetimes. Ids count within one file; join files by path and
  kind. Four functions of `core::char` share a path. Unstable type parameters with a default, such as a map's allocator, must be left out.
- 16,500 of the 20,300 stable functions are in `std::arch`. Most need a processor feature, and are not marked unsafe.
- **rustc as judge:** glue for the other 3,132 safe ones, 2,895 accepted, in three rounds of under a second. Every error had one line, so one item.
  Largest groups: 104 want a function, 30 an unstable feature. For Windows, checked on Linux: 2,843 in common; all others are in `std::os`.
- An assertion in a `const` block passes `cargo check` and fails the build. Killed or starved, rustc ends with 137, 134, 127, or 1 and an error
  without a line.
- **Not tried:** trait methods (7,900 implementations), size and build time with real conversions, and a build for Windows.
- **Typed functions must allow** a borrowed argument (1,001 of them), a result that borrows from an argument (327), 8 arguments, and a plain `fn` that
  is given to them, without a macro on its definition. The 2,895 have 543 shapes of signature, so the code that reads arguments can be shared.
