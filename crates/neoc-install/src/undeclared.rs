use std::collections::BTreeSet;

use crate::{aliases, archive::Files, lock::Package, names, project::FROM_PROJECT};

/// The names that a package loads others by, but that neither it nor its `neoc.toml` explains. Luau looks for them in the
/// project then, so the package works for its author and perhaps for nobody else.
pub fn find(files: &Files, package: &Package) -> BTreeSet<String> {
    let own: Vec<_> = files
        .texts(aliases::FILE)
        .flat_map(|(_, text)| aliases::names_of_others(text, FROM_PROJECT))
        .collect();
    let is_explained = |name: &str| {
        let mut known = package.dependencies.keys().chain(&own);
        names::is_taken(name) || known.any(|known| known.eq_ignore_ascii_case(name))
    };
    let used = files
        .texts(".luau")
        .chain(files.texts(".lua"))
        .flat_map(|(_, source)| used_in(source));
    used.filter(|name| !is_explained(name))
        .map(str::to_owned)
        .collect()
}

/// The names in every `require("@name/file")` of a source, also in one inside a comment.
fn used_in(source: &str) -> impl Iterator<Item = &str> {
    source.split("require").skip(1).filter_map(|rest| {
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('(').unwrap_or(rest).trim_start();
        let rest = rest.strip_prefix(['"', '\'', '`'])?.strip_prefix('@')?;
        let end = rest.find(['/', '"', '\'', '`', '\n'])?;
        // Anything else is made while the script runs, such as `@{name}`.
        Some(&rest[..end]).filter(|name| names::is_valid(name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_every_way_to_write_a_name() {
        let source = r#"
            local a = require("@a")
            local b = require '@b/file'
            local c = require( `@c` )
            local d = require("./d")
            local e = required("@e")
            local f = require(path)
            local g = require(`@{g}`)
        "#;
        assert_eq!(used_in(source).collect::<Vec<_>>(), ["a", "b", "c"]);
    }
}
