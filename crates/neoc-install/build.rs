/// The system that `neoc` is built for tells which native modules it can load.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let system = std::env::var("TARGET").unwrap();
    println!("cargo::rustc-env=SYSTEM={system}");
}
