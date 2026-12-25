use std::collections::BTreeMap;

use crate::{Error, release::Release};

/// What a project or a package calls the packages that it uses, as in `require("@pears")`.
pub type Dependencies = BTreeMap<String, Release>;

/// The aliases that neoc and Luau have themselves.
const TAKEN: [&str; 6] = ["batteries", "lute", "neoc", "rust", "self", "std"];

pub fn is_taken(name: &str) -> bool {
    TAKEN.iter().any(|taken| taken.eq_ignore_ascii_case(name))
}

/// Whether Luau can find something by this name, and every system can have a folder with it.
pub fn is_valid(name: &str) -> bool {
    let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    name.bytes().all(is_allowed) && !name.trim_matches('.').is_empty()
}

pub fn check(name: &str) -> Result<(), Error> {
    if !is_valid(name) {
        return Err(format!(
            "`{name}` cannot be the name of a package: use letters, digits, `-`, `_` and `.`"
        ));
    }
    if is_taken(name) {
        return Err(format!(
            "`{name}` cannot be the name of a package, because neoc has an `@{name}` itself"
        ));
    }
    Ok(())
}
