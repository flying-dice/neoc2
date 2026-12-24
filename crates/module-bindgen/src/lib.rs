//! Plans what a Luau module offers of a Rust crate.
//!
//! Reads what rustdoc says about the crate, asks rustc what compiles, and gives every public item an
//! answer: scripts get it, or the reason why not. The bindings and the Luau types will be printed from
//! the same [`Plan`].

mod crates;
mod decide;
mod errors;
mod functions;
mod judge;
mod modules;
pub mod plan;
mod public;
mod report;
mod route;
#[cfg(test)]
mod tests;
mod types;

use std::{error::Error, ffi::OsString, path::Path};

pub use plan::Plan;

/// The plan of the crate whose JSON is the first file. The others, in any order, are of the crates that
/// it takes items from, or whose types it uses. With `rustc_arguments`, rustc must find the crate and
/// those that it uses.
pub fn plan(
    files: &[impl AsRef<Path>],
    rustc_arguments: &[OsString],
) -> Result<Plan, Box<dyn Error>> {
    decide::plan(&crates::Crates::read(files)?, rustc_arguments)
}
