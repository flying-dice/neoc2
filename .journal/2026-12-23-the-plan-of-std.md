# 2026-12-23: the plan of std

What tripped the bindgen's first part, on Rust 1.100.0.

- **`rustdoc-types` 0.61 is format 61**, which 1.100.0 writes. The minor version is the format.
- **Methods of primitive types are in `paths` as functions of a module.** So `core::char::from_u32` is there twice: the function, and the method of
  `char`. Joining by path and kind works once the members of `impl` blocks are left out.
- **A primitive type is described more than once.** `f64` has methods in core and in std. std's file also repeats some of core's, with another
  `crate_id`. Each file is only believed about its own crate.
- `pub use` of a primitive type has no id. `std::i32`, the old module, is hidden, so rustdoc names it and says nothing about it.
- **Stable items in unstable modules** exist, so the whole way to an item counts. The shortest stable path is the one to print.
- Conditions such as `doc(cfg(unix))` belong to the path, not to the item: `_mm_pause` is in `arch::x86` and in `arch::x86_64`.
- `impl NonZero<u8>` and `impl NonZero<u16>` both have a `from_str_radix`. A path does not say which.
- **std's own file depends on the system it is made on**: 13 unstable items are only in the one from Linux. core and alloc are the same.
- A type parameter that is in no argument and no result can still be fine: `T` in `range<T, R: RangeBounds<T>>` can be any type that fits, while
  `size_of::<T>` needs a name.
- **A check that found the rules right:** a file that casts each offered function of std to the signature in the plan. rustc took all 780 without an
  open type, and with `&str` 26 of the 28 others. It refused `io::read_to_string` and `str::trim_matches`, as it should.
