//! A crate whose private items say more than its public ones.

pub fn fail() -> Result<(), Broken> {
    helper()
}

fn helper() -> Result<(), Broken> {
    Err(Broken)
}

#[derive(Debug)]
pub struct Broken;

impl Broken {
    /// Nobody describes the type here, and nobody can call the function.
    fn kind(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
}

impl std::error::Error for Broken {}

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "broken since {:?}", self.kind())
    }
}
