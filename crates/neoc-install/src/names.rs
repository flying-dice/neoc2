use std::collections::BTreeMap;

use crate::{Error, release::Release};

/// What a project or a package calls the packages that it uses, as in `require("@pears")`.
pub type Dependencies = BTreeMap<String, Release>;

/// The aliases that neoc and Luau have themselves.
const TAKEN: [&str; 6] = ["batteries", "lute", "neoc", "rust", "self", "std"];

pub fn is_taken(name: &str) -> bool {
    TAKEN.iter().any(|taken| taken.eq_ignore_ascii_case(name))
}

/// Whether Luau can find something by this name.
pub fn is_valid(name: &str) -> bool {
    let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    name.bytes().all(is_allowed) && !name.trim_matches('.').is_empty()
}

/// Whether every system can have a file or folder with this name.
pub fn is_portable(name: &str) -> bool {
    let is_refused = |letter: char| letter.is_control() || r#"/\:*?"<>|"#.contains(letter);
    !name.contains(is_refused) && !name.ends_with(['.', ' ']) && !is_device(name)
}

/// Whether Windows takes this name for a device, whatever is behind a dot, as in `aux.luau`.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    let has_number =
        |rest: &str| ["1", "2", "3", "4", "5", "6", "7", "8", "9", "¹", "²", "³"].contains(&rest);
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || ["COM", "LPT"]
            .iter()
            .any(|port| stem.strip_prefix(port).is_some_and(has_number))
}

/// Reads a name that somebody has chosen. It can be [taken](is_taken), because packages for Lute do that. Then the package gets
/// no alias, and `@lute` stays the one of neoc.
pub fn add(dependencies: &mut Dependencies, name: &str, release: Release) -> Result<(), Error> {
    if !is_valid(name) {
        return Err(cannot_be(name));
    }
    if dependencies
        .keys()
        .any(|other| other.eq_ignore_ascii_case(name))
    {
        return Err(format!(
            "`{name}` is there twice, because Luau does not tell upper from lower case"
        ));
    }
    dependencies.insert(name.to_owned(), release);
    Ok(())
}

fn cannot_be(name: &str) -> Error {
    format!("`{name}` cannot be the name of a package: use letters, digits, `-`, `_` and `.`")
}

/// For a name that neoc chooses, which must become an alias.
pub fn check_free(name: &str) -> Result<(), Error> {
    if !is_valid(name) {
        return Err(cannot_be(name));
    }
    if is_taken(name) {
        return Err(format!(
            "`{name}` cannot be the name of a package, because neoc has an `@{name}` itself"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_must_be_one_for_luau() {
        let release: Release = "a/pears@v1.0.0".parse().unwrap();
        let mut dependencies = Dependencies::new();
        let mut add = |name| add(&mut dependencies, name, release.clone());
        // A package can use Lute's sources, but `@lute` stays what it is.
        add("Lute").unwrap();
        assert!(add("lute").unwrap_err().contains("twice"));
        assert!(add("my pears").unwrap_err().contains("cannot be the name"));
        assert!(
            check_free("std")
                .unwrap_err()
                .contains("neoc has an `@std` itself")
        );
    }
}
