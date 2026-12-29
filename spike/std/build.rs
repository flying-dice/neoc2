//! Adapt just the generated string comparisons. Production should emit from Plan directly.
use std::{env, fs, path::PathBuf};
fn main() {
    let input = "../../crates/rust-std/generated/bindings.rs";
    println!("cargo:rerun-if-changed={input}");
    let bindings = fs::read_to_string(input).unwrap();
    let mut cmp = String::from("neoc_module::Module::new()");
    for name in ["min", "max"] {
        let start = format!("::luau_vm::Offer::new(c\"{name}\", ");
        let call = format!("::std::cmp::{name}(a0, a1)");
        let signature = "|a0: &str, a1: &str|";
        let expected = format!("{start}{signature} ::luau_vm::copied({call})),");
        let line = bindings
            .lines()
            .map(str::trim)
            .find(|line| *line == expected)
            .expect("regenerate the v1 adapter for the new bindgen output");
        let closure = line
            .strip_prefix(&start)
            .unwrap()
            .strip_suffix("),")
            .unwrap()
            .replace("::luau_vm::copied", "String::from");
        cmp.push_str(&format!(".function(\"{name}\", {closure})"));
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(
        out.join("exports.rs"),
        format!("neoc_module::export!(|| neoc_module::Module::new().module(\"cmp\", {cmp}));"),
    )
    .unwrap();
}
