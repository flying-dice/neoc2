//! The names by which a program allows modules.

use std::{borrow::Cow, collections::BTreeSet};

/// The modules that reach nothing outside of the script but a clock and random bytes, and so need no permission. To add one, look at what each of its
/// functions calls, and at the methods of the values that it returns: a script can call those without this module. A test
/// shows the functions that a new Rust adds.
pub const REACH_NOTHING: [&str; 13] = [
    "@lute/crypto",
    "@lute/task",
    "@lute/time",
    // What runs in the other VM needs the same permissions as the script.
    "@lute/vm",
    "@neoc/handles",
    "@rust/std/any",
    "@rust/std/cmp",
    "@rust/std/convert",
    "@rust/std/hint",
    "@rust/std/mem",
    "@rust/std/primitive",
    "@rust/std/str",
    "@rust/std/string",
];

/// The module of Lute's library that is made of this one of Rust. Its permission is for both, so that this one is no way
/// around it. `None` for a module that has a permission of its own.
pub fn lute_module_for(module: &str) -> Option<String> {
    match module {
        "@neoc/program" | "@rust/lute/environment" => Some("@lute/process".to_owned()),
        "@neoc/fs" => Some("@lute/fs".to_owned()),
        "@neoc/stdio" => Some("@lute/io".to_owned()),
        "@neoc/luau" => Some("@lute/luau".to_owned()),
        "@neoc/crypto" => Some("@lute/crypto".to_owned()),
        "@neoc/task" => Some("@lute/task".to_owned()),
        "@neoc/time" => Some("@lute/time".to_owned()),
        "@neoc/vm" => Some("@lute/vm".to_owned()),
        "@rust/lute/net_client" => Some("@lute/net/client".to_owned()),
        "@neoc/requests" | "@rust/lute/net_server" => Some("@lute/net/server".to_owned()),
        _ => Some(format!("@lute{}", module.strip_prefix("@rust/lute")?)),
    }
}

/// The name by which people allow this module.
pub fn name_to_allow(module: &str) -> Cow<'_, str> {
    lute_module_for(module).map_or(module.into(), Cow::Owned)
}

pub fn is_covered(module: &str, names: &BTreeSet<String>) -> bool {
    names_that_cover(module).any(|name| names.contains(name))
}

/// The module itself, and those that it is inside of: `@rust/std` brings `@rust/std/fs`, but not the other way around.
pub fn names_that_cover(module: &str) -> impl Iterator<Item = &str> {
    let around = module.match_indices('/').map(|(end, _)| &module[..end]);
    around.chain([module])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_covers_only_what_is_inside_it() {
        let names = BTreeSet::from(["@rust/std".to_owned()]);
        for module in ["@rust/std", "@rust/std/fs", "@rust/std/os/unix"] {
            assert!(is_covered(module, &names), "{module}");
        }
        for module in ["@rust", "@rust/stdio", "@lute/fs"] {
            assert!(!is_covered(module, &names), "{module}");
        }
    }
}
