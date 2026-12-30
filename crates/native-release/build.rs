/// As for `neoc-install`, whose `system.rs` this has: the system that a recorded library is for.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let system = std::env::var("TARGET").unwrap();
    println!("cargo::rustc-env=SYSTEM={system}");
}
