use std::env;

/// As much as Linux gives. It must be at least `Vm::STACK_SIZE`, and Windows only gives a program 1 MB by itself.
const WINDOWS_STACK_SIZE: usize = 8 << 20;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        let is_msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
        let option = if is_msvc { "/STACK:" } else { "-Wl,--stack," };
        println!("cargo::rustc-link-arg={option}{WINDOWS_STACK_SIZE}");
    }
}
