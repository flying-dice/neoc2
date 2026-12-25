use std::{collections::BTreeSet, path::Path};

use crate::{aliases, archive::Files, lock::Package, names, project::FROM_PROJECT};

/// The names that a package loads others by, but that neither it nor its `neoc.toml` explains. Luau looks for them in the
/// project then, so the package works for its author and perhaps for nobody else.
pub fn find(files: &Files, package: &Package) -> BTreeSet<String> {
    let own: Vec<_> = files
        .texts(aliases::FILE)
        .map(|(path, text)| {
            (
                folder_of(path),
                aliases::names_of_others(text, FROM_PROJECT),
            )
        })
        .collect();
    let is_explained = |name: &str, start: Option<&Path>| {
        // Luau looks in the folder where it starts, and in those around it.
        let around = own
            .iter()
            .filter(|(folder, _)| start.is_some_and(|start| start.starts_with(folder)));
        let mut known = package
            .dependencies
            .keys()
            .chain(around.flat_map(|(_, names)| names));
        names::is_taken(name) || known.any(|known| known.eq_ignore_ascii_case(name))
    };
    let mut undeclared = BTreeSet::new();
    for (path, source) in files.texts(".luau").chain(files.texts(".lua")) {
        let start = start_of(path);
        let names = used_in(source).filter(|name| !is_explained(name, start));
        undeclared.extend(names.map(str::to_owned));
    }
    undeclared
}

/// The folder where Luau starts to look for the names in a file. An `init.luau` is the module that its folder is, so that
/// is the folder around it, which is `None` for the one of the package.
fn start_of(file: &str) -> Option<&Path> {
    let folder = folder_of(file);
    let is_init = Path::new(file)
        .file_stem()
        .is_some_and(|stem| stem.eq_ignore_ascii_case("init"));
    if is_init {
        folder.parent()
    } else {
        Some(folder)
    }
}

/// Empty for the folder of the package.
fn folder_of(file: &str) -> &Path {
    Path::new(file).parent().unwrap_or(Path::new(""))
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
    fn an_init_is_looked_at_from_outside_of_its_folder() {
        let start = |file| start_of(file).map(|folder| folder.to_str().unwrap());
        assert_eq!(start("init.luau"), None);
        assert_eq!(start("a.luau"), Some(""));
        assert_eq!(start("src/init.lua"), Some(""));
        assert_eq!(start("src/a.luau"), Some("src"));
    }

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
