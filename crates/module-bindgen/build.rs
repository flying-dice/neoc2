//! Keeps which rustc builds the driver, and for which system, since only its libraries fit.

use std::{env, error::Error, process::Command};

fn main() -> Result<(), Box<dyn Error>> {
    let mut rustc = Command::new(env::var("RUSTC")?);
    let output = rustc.arg("--version").output()?;
    if !output.status.success() {
        return Err(format!("{rustc:?} ended with {}", output.status).into());
    }
    let version = String::from_utf8(output.stdout)?;
    println!("cargo::rustc-env=RUSTC_OF_THE_DRIVER={}", version.trim());
    println!("cargo::rustc-env=SYSTEM={}", env::var("TARGET")?);
    println!("cargo::rerun-if-changed=build.rs");
    Ok(())
}
