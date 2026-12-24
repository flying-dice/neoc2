//! Keeps which rustc builds the driver, and for which system, since only its libraries fit.

use std::{env, process::Command};

fn main() {
    let rustc = env::var_os("RUSTC").unwrap();
    let output = Command::new(rustc).arg("--version").output().unwrap();
    let version = String::from_utf8(output.stdout).unwrap();
    let system = env::var("TARGET").unwrap();
    println!("cargo::rustc-env=SYSTEM={system}");
    println!(
        "cargo::rustc-env=RUSTC_OF_THE_DRIVER={} for {system}",
        version.trim()
    );
    println!("cargo::rerun-if-changed=build.rs");
}
