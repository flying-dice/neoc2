/// Luau's compiler needs more for deeply nested source than the 1 MB that Windows gives a program.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        println!("cargo::rustc-link-arg=/STACK:8388608"); // What Linux gives.
    }
}
