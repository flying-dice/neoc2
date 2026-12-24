# 2026-12-23: the plan of std

What tripped the bindgen's first part, which read rustdoc's JSON, on Rust 1.100.0.

- **`rustdoc-types` 0.61 is format 61**: the minor version is the format. `serde_json` stops at 128 levels of JSON, which 21 `Box` in each other need.
- **Methods of primitive types are in `paths` as functions of a module.** So `core::char::from_u32` is there twice: the function, and the method of
  `char`. Joining by path and kind works once the members of `impl` blocks are left out.
- **A primitive type is described more than once.** `f64` has methods in core and in std. std's file also repeats some of core's, with another
  `crate_id`. A file is believed about another crate only if that crate's own file is missing or lacks the type.
- `pub use` of a primitive type has no id. `std::i32`, the old module, is hidden, so rustdoc names it and says nothing about it.
- **Stable items in unstable modules** exist. Each name of a path counts, not the `use` or `impl` behind it. rustc still lets four through.
- **Do not follow every path to a module.** Where modules offer each other, nine of them took 8 GB. One path for each is enough.
- `doc(cfg(..))` belongs to the path, not to the item: `_mm_pause` is in `arch::x86` and in `arch::x86_64`. It does not say what was compiled.
- **rustc's time for functions in `const _: () = { .. }` grows with the square of their number**: 34 s for 14,400. In modules, they take 1 s.
- **std's own file depends on the system it is made on**: 13 unstable items are only in the one from Linux. core and alloc are the same.
- **For `extern crate base as other`, rustdoc writes `name: other, rename: base`**, the reverse of what `rustdoc-types` documents.
- **Not in the JSON at all:** `impl dyn Trait { .. }`, and what alloc adds to slices. What it adds to `str` is only in std's file. A file can tell its
  own version, but not the version of a crate that it refers to.
- **Rules that predict rustc need a fix for every review.** They were about names that clash, private types, lifetimes and bounds, and 30,000
  generated signatures found more each time. So [rustc decides](2026-12-24-the-panel-about-the-bindgen.md) now, and nothing reads the JSON.
