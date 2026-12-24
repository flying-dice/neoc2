//! Keeps which rustc builds the driver, since only that one's libraries fit it.

use std::{env, process::Command};

fn main() {
    let rustc = env::var_os("RUSTC").unwrap();
    let output = Command::new(rustc).arg("--version").output().unwrap();
    let version = String::from_utf8(output.stdout).unwrap();
    println!("cargo::rustc-env=RUSTC_OF_THE_DRIVER={}", version.trim());
    println!("cargo::rerun-if-changed=build.rs");
}
