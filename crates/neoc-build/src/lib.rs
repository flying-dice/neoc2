//! Generates the native module of a whole crate while cargo builds a project, for `neoc`.
//!
//! The project is a library with `crate-type = ["cdylib"]`. It depends on `neoc-module` and on the crate, and has this crate
//! among its build dependencies, from the same commit as `neoc-module`. Its `build.rs`:
//!
//! ```ignore
//! fn main() {
//!     neoc_build::bind("std");
//! }
//! ```
//!
//! And its `src/lib.rs`:
//!
//! ```ignore
//! include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
//! ```
//!
//! Its `rust-toolchain.toml` names the Rust version of ours, with the components `rustc-dev` and `llvm-tools`.
//! `requirements/MODULE-BINDGEN.md` says what scripts get of a crate.

#![allow(
    clippy::needless_doctest_main,
    reason = "a build script is a whole program"
)]

mod generator;
mod plan_package;
mod project;
mod toolchain;

use std::{env, error::Error, fs, path::PathBuf, process};

use generator::Generator;
use project::Project;

/// What `src/lib.rs` of the project includes.
const BINDINGS: &str = "bindings.rs";

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Writes `bindings.rs` into `OUT_DIR`, the native module of a crate that the project uses, by the name that the project has for it.
/// `std`, `core` and `alloc` are always there. Beside it are `native.luau`, its Luau types, and `native.md`, which says
/// what is not in it and why.
///
/// Only for a build script. If it cannot be done, cargo shows why, and the build fails.
pub fn bind(crate_name: &str) {
    if let Err(error) = try_to_bind(crate_name) {
        for line in error.to_string().lines() {
            println!("cargo::error={line}");
        }
        process::exit(1);
    }
}

fn try_to_bind(crate_name: &str) -> Outcome {
    let project = Project::of_build_script()?;
    toolchain::check()?;
    let out = PathBuf::from(variable("OUT_DIR")?);
    let package = out.join("neoc-build");
    plan_package::write(&package, &project, crate_name)?;
    let generator = Generator::build(&package.join("generator"))?;
    generator.write_native_module(&package, &out, crate_name)?;
    let source = fs::read_to_string(out.join("native.rs"))?;
    fs::write(out.join(BINDINGS), as_module(&source))?;
    project.watch();
    Ok(())
}

/// An `include!` takes no attributes for the whole file, which the source starts with.
fn as_module(source: &str) -> String {
    let (attributes, rest): (Vec<_>, Vec<_>) =
        source.lines().partition(|line| line.starts_with("#!["));
    let attributes = attributes.join("\n").replace("#![", "#[");
    let rest = rest.join("\n");
    format!("{attributes}\nmod neoc_bindings {{\n{rest}\n}}\n")
}

/// Cargo sets it for every build script.
fn variable(name: &str) -> Outcome<String> {
    env::var(name).map_err(|_| {
        format!("there is no {name}: only a build script that cargo runs can use this").into()
    })
}

#[cfg(test)]
mod tests {
    use super::as_module;

    #[test]
    fn what_is_for_the_whole_file_is_for_the_module() {
        let source = "// Generated.\n#![allow(warnings)]\n\nstruct Held;\n";
        let expected =
            "#[allow(warnings)]\nmod neoc_bindings {\n// Generated.\n\nstruct Held;\n}\n";
        assert_eq!(as_module(source), expected);
    }
}
