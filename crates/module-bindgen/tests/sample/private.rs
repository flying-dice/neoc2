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
