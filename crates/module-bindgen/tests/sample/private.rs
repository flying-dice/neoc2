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

/// Only `fifth` can use the constructor, so the function is here too.
pub use self::{fifth::Closed, sixth::*};

mod fifth {
    pub struct Closed(u8);
}
mod sixth {
    #[expect(non_snake_case)]
    pub fn Closed() {}
}

/// rustdoc leaves this out of its JSON, even with `--document-private-items`. So nothing of `fourth` is here.
use fourth::*;

mod fourth {
    pub fn brought_for_ourselves() {}
}

/// Only the functions of `second` are here: `first` keeps its own names, and these hide those of `third`.
pub use self::{first::*, second::*};

mod first {
    pub use super::third::*;
    fn name() {}
    struct constructor(u8);
}
mod second {
    pub fn name() {}
    pub fn constructor() {}
}
mod third {
    pub fn name() {}
    pub fn constructor() {}
}
