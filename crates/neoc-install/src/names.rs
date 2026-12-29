use std::collections::{BTreeMap, BTreeSet};

use crate::{Error, source::Source};

/// What a project or a package calls the packages that it uses, as in `require("@pears")`.
pub type Dependencies = BTreeMap<String, Source>;

/// The host passes its embedded aliases to the installer. Standalone invocations
/// retain the shipping CLI defaults. Luau itself always owns @self.
static HOST: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// One installation per process. Tests that call the resolver directly use the standalone defaults.
pub fn configure_host(aliases: String) {
    HOST.get_or_init(|| aliases);
}

pub fn is_taken(name: &str) -> bool {
    reserved(
        name,
        HOST.get().map_or("lute,neoc,rust,std", String::as_str),
    )
}

fn reserved(name: &str, aliases: &str) -> bool {
    name.eq_ignore_ascii_case("self")
        || aliases
            .split(',')
            .any(|alias| !alias.is_empty() && alias.eq_ignore_ascii_case(name))
}

/// Whether Luau can find something by this name.
pub fn is_valid(name: &str) -> bool {
    let is_allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    name.bytes().all(is_allowed) && !name.trim_matches('.').is_empty()
}

/// In bytes, for a file or folder. Most drives for Linux take no more, and no other takes less.
const LONGEST_NAME: usize = 255;

/// Whether every system can have a file or folder with this name.
pub fn is_portable(name: &str) -> bool {
    let is_refused = |letter: char| letter.is_control() || r#"/\:*?"<>|"#.contains(letter);
    !name.is_empty()
        && name.len() <= LONGEST_NAME
        && !name.contains(is_refused)
        && !name.ends_with(['.', ' '])
        && !is_device(name)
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

/// Checks names that somebody has chosen for packages, and puts those together. `Err` if a name is not valid, or is there twice in upper or lower
/// case.
///
/// A name can be [taken](is_taken), because packages for Lute do that. Then the package gets no alias, and `@lute` stays the
/// one of neoc. Only the [types of `@rust/std`](crate::rust_types) get one.
pub fn checked_dependencies<'a>(
    named: impl Iterator<Item = Result<(&'a str, Source), Error>>,
) -> Result<Dependencies, Error> {
    let mut known = BTreeSet::new();
    let named = named.map(|named| {
        let (name, source) = named?;
        if !is_valid(name) {
            return Err(cannot_be(name));
        }
        if !known.insert(name.to_ascii_lowercase()) {
            return Err(format!(
                "`{name}` is there twice, because Luau does not tell upper from lower case"
            ));
        }
        Ok((name.to_owned(), source))
    });
    named.collect()
}

fn cannot_be(name: &str) -> Error {
    format!(
        "`{name}` cannot be the name of a package: use letters from a to z in upper or lower case, digits, `-`, `_` and `.`, and not only dots"
    )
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
    fn only_the_host_and_luau_reserve_aliases() {
        assert!(reserved("SELF", ""));
        assert!(!reserved("std", ""));
        assert!(!reserved("lute", ""));
        assert!(reserved("Custom", "other,custom"));
    }

    #[test]
    fn a_name_must_be_one_for_luau() {
        let source: Source = "a/pears@v1.0.0".parse().unwrap();
        let collect = |names: &[&'static str]| {
            let named = names.iter().map(|name| Ok((*name, source.clone())));
            checked_dependencies(named).map(|dependencies| dependencies.len())
        };
        // A package can use Lute's sources, but `@lute` stays what it is.
        assert_eq!(collect(&["Lute", "pears"]), Ok(2));
        assert!(collect(&["Lute", "lute"]).unwrap_err().contains("twice"));
        let error = collect(&["my pears"]).unwrap_err();
        assert!(error.contains("cannot be the name"));
        assert!(
            check_free("std")
                .unwrap_err()
                .contains("neoc has an `@std` itself")
        );
    }
}
