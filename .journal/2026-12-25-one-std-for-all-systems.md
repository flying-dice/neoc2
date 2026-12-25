# 2026-12-25: one std module for all systems

How one Linux machine makes the module of std for every system, on Rust 1.100.0.

- **rustc plans for a system that is not there.** With `--target` and the std of that system from rustup, the bindgen asks and builds as usual. Its
  build ends before the linker. Six systems take 8 s together on 4 cores, and 9 s to download.
- **Only `luau-sys` needs a C++ compiler for the system.** Since it has `links = "luau"`, `--config 'target.SYSTEM.luau.rustc-link-lib=[]'` takes the
  place of its build script. The crates compile, and only cannot be linked to a program.
- **What differs in std**: three functions in `os::unix`, two in `os::windows`, and three in `arch::x86_64`. All 810 other functions are the same everywhere.
- **`#[cfg(..)]` works on an item of `vec![..]`** and of an array.
- **A large `static` costs every start.** The names and reasons as `&'static [..]` were 1,160 addresses that the system corrects when it loads the
  program: 0.015 ms of 1.8. Behind a function that makes a `Vec`, as the functions already were, they cost nothing until someone asks.
