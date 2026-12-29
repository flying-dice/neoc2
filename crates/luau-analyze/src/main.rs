//! Luau's own `luau-analyze`, from the same version of Luau as `luau-sys`, for the tests of the Luau types.
//!
//! There is nothing here: `main` is the one in Luau's `CLI/src/Analyze.cpp`, of which `build.rs` compiles a copy. It has one option more:
//! with `--bare-packages`, `require("pears")` means `require("@pears")`, as for a host of `luau-vm` that has bare packages.
#![no_main]
