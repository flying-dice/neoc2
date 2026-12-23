//! Turns a Rust crate into a Luau module.
//!
//! Reads what rustdoc says about the crate, and gives every public item an answer: scripts get it,
//! or the reason why not. The bindings and the Luau types will be printed from the same [`Plan`].

mod choices;
mod crates;
mod decide;
mod errors;
mod functions;
pub mod plan;
mod public;
mod report;
#[cfg(test)]
mod tests;
mod types;

use std::{error::Error, path::Path};

pub use plan::Plan;

/// Reads the JSON of a crate, and after it that of the crates it takes items from.
pub fn plan(files: &[impl AsRef<Path>]) -> Result<Plan, Box<dyn Error>> {
    Ok(decide::plan(&crates::Crates::read(files)?))
}
