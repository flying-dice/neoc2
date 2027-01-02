//! Whether the project has the Rust that the generator needs. Without it, cargo would print hundreds of errors of ours.

use std::{env, fs, path::Path, process::Command};

use crate::{Outcome, variable};

/// The generator works with this version only.
const OURS: &str = include_str!("../../../../rust-toolchain.toml");

pub fn check() -> Outcome {
    let ours: toml::Table = OURS.parse()?;
    let wanted = ours["toolchain"]["channel"].as_str().unwrap_or_default();
    let version = ask_rustc("--version")?;
    // As in `rustc 1.100.0 (0ef1bc386 2026-11-09)`.
    let has = version.split(' ').nth(1).unwrap_or_default();
    if has != wanted {
        return Err(format!(
            "to export a crate, neoc-build needs Rust {wanted}, and this project has {has}\n\
             write a rust-toolchain.toml into the project: {}",
            settings(wanted)
        )
        .into());
    }
    let installed = Path::new(&ask_rustc("--print=sysroot")?)
        .join("lib/rustlib")
        .join(variable("HOST")?);
    // Each has these on every system.
    for (component, folder, file) in [
        ("rustc-dev", "lib", "librustc_middle-"),
        ("llvm-tools", "bin", "llvm-ar"),
    ] {
        if !has_file(&installed.join(folder), file) {
            return Err(format!(
                "Rust {wanted} lacks the component {component}, which neoc-build needs\n\
                 run `rustup component add --toolchain {wanted} rustc-dev llvm-tools`, or write a rust-toolchain.toml into \
                 the project, and rustup does it: {}",
                settings(wanted)
            )
            .into());
        }
    }
    Ok(())
}

/// On one line, as an error of cargo is.
fn settings(version: &str) -> String {
    format!(
        r#"toolchain = {{ channel = "{version}", profile = "minimal", components = ["rustc-dev", "llvm-tools"] }}"#
    )
}

fn ask_rustc(question: &str) -> Outcome<String> {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc).arg(question).output()?;
    if !output.status.success() {
        return Err(format!("`rustc {question}` ended with {}", output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn has_file(folder: &Path, start: &str) -> bool {
    fs::read_dir(folder).is_ok_and(|files| {
        files
            .flatten()
            .any(|file| file.file_name().to_string_lossy().starts_with(start))
    })
}
