//! The Luau types of `@rust/std`. `neoc` has the module itself, so the package has only the types, for Luau's checker and
//! editors. Each version of it is for the `neoc` of the same version. For a host that does not reserve `rust`, it is a name like
//! any other.

use crate::{lock::Lock, names::ReservedAliases};

/// What this package calls itself. The alias leads to its `std.luau`.
const NAME: &str = "rust";

/// Whether a project means this package by the name. A script that runs still gets the `@rust` of neoc, which comes before every alias.
pub fn is_named(name: &str, reserved: &ReservedAliases) -> bool {
    reserved.has(NAME) && name.eq_ignore_ascii_case(NAME)
}

/// Nothing if the project has no such types, or those for this `neoc`.
pub fn warning_for_version(lock: &Lock, reserved: &ReservedAliases) -> Option<String> {
    let mut dependencies = lock.dependencies.iter();
    let (_, wanted) = dependencies.find(|(name, _)| is_named(name, reserved))?;
    let types = &lock.packages[&wanted.line()];
    let neoc = env!("CARGO_PKG_VERSION");
    let (version, advice) = match types.source.release() {
        Some(release) => (
            release.version.to_string(),
            format!("Run `neoc install {}@v{neoc}`", release.repository),
        ),
        None => (
            types.version.clone().unwrap_or_else(|| "?".to_owned()),
            "Install the types for this one".to_owned(),
        ),
    };
    (version != neoc).then(|| {
        format!(
            "warning: the types of `@rust/std` are for neoc {version}, and this is neoc {neoc}. {advice}"
        )
    })
}
