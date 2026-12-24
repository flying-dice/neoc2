//! A crate that is described with its private items.

pub fn fail() -> Result<(), Broken> {
    helper()
}

fn helper() -> Result<(), Broken> {
    Err(Broken)
}

#[derive(Debug)]
struct Broken;

impl std::error::Error for Broken {}

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("broken")
    }
}

pub struct Open;

impl Open {
    fn secret() {}
}

/// rustdoc leaves this out of its JSON, even with `--document-private-items`. So nothing of `fourth` is here.
use fourth::*;

mod fourth {
    pub fn brought_for_ourselves() {}
}

/// Only the `name` of `second` is here: `first` keeps its own, and that hides the one of `third`.
pub use self::{first::*, second::*};

mod first {
    pub use super::third::*;
    fn name() {}
}
mod second {
    pub fn name() {}
}
mod third {
    pub fn name() {}
}
