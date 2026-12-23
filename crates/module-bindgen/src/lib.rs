//! Turns a Rust crate into a Luau module.
//!
//! Reads what rustdoc says about the crate, and gives every public item an answer: scripts get it,
//! or the reason why not. The bindings and the Luau types will be printed from the same [`Plan`].

mod choices;
mod conditions;
mod crates;
mod decide;
mod errors;
mod functions;
mod json;
pub mod plan;
mod public;
mod report;
#[cfg(test)]
mod tests;
mod types;

use std::{error::Error, path::Path};

pub use plan::Plan;

/// The plan of the crate whose JSON is the first file. The others, in any order, are of the crates that
/// it takes items from, or whose types it uses.
pub fn plan(files: &[impl AsRef<Path>]) -> Result<Plan, Box<dyn Error>> {
    Ok(decide::plan(&crates::Crates::read(files)?))
}
