use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::{aliases, archive::Files, lock::Package, names, project::FROM_PROJECT};

/// The names that a package loads others by, but that neither it nor its `neoc.toml` explains. Luau looks for them in the
/// project then, so the package works for its author and perhaps for nobody else.
pub fn find(files: &Files, package: &Package) -> BTreeSet<String> {
    let named_in = names_by_folder(files);
    let is_explained = |name: &str, start: Option<&Path>| {
        let mut dependencies = package.dependencies.keys();
        // Luau looks in the folder where it starts, and in those around it.
        let mut around = start.into_iter().flat_map(Path::ancestors);
        names::is_taken(name)
            || dependencies.any(|known| known.eq_ignore_ascii_case(name))
            || around.any(|folder| match named_in.get(folder) {
                Some(Names::Known(names)) => names.contains(&name.to_ascii_lowercase()),
                Some(Names::Unknown) => true,
                None => false,
            })
    };
    let mut undeclared = BTreeSet::new();
    for (path, source) in files.texts(".luau").chain(files.texts(".lua")) {
        let start = start_of(path);
        let names = used_in(source)
            .into_iter()
            .filter(|name| !is_explained(name, start));
        undeclared.extend(names.map(str::to_owned));
    }
    undeclared
}

/// The names that the settings in one folder give to files.
enum Names {
    /// In lower case.
    Known(BTreeSet<String>),
    /// A `.config.luau` is a program, so nobody knows here which names it has.
    Unknown,
}

fn names_by_folder(files: &Files) -> BTreeMap<&Path, Names> {
    let known = files.named(aliases::FILE).map(|(path, text)| {
        let names = aliases::names_of_others(text, FROM_PROJECT).into_iter();
        let names = names.map(|name| name.to_ascii_lowercase()).collect();
        (parent_of(path), Names::Known(names))
    });
    let programs = files.named(aliases::LUAU_FILE);
    let unknown = programs.map(|(path, _)| (parent_of(path), Names::Unknown));
    known.chain(unknown).collect()
}

/// The folder where Luau starts to look for the names in a file. An `init.luau` is the module that its folder is, so that
/// is the folder around it, which is `None` for the one of the package.
fn start_of(file: &str) -> Option<&Path> {
    let folder = parent_of(file);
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
fn parent_of(file: &str) -> &Path {
    Path::new(file).parent().unwrap_or(Path::new(""))
}

/// The names in every `require("@name/file")` of a source, also in one inside a comment.
fn used_in(source: &str) -> Vec<&str> {
    let is_in_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    let mut names = Vec::new();
    // What is before this is done: the argument of a `require` can have this word in it too.
    let mut done = 0;
    for (start, word) in source.match_indices("require") {
        let end = start + word.len();
        let is_word =
            !source[..start].ends_with(is_in_word) && !source[end..].starts_with(is_in_word);
        if start < done || !is_word {
            continue;
        }
        let argument = source[end..].trim_start();
        let argument = argument.strip_prefix('(').unwrap_or(argument).trim_start();
        let Some(text) = string_at_start(argument) else {
            continue;
        };
        done = source.len() - argument.len() + text.len();
        let name = text
            .strip_prefix('@')
            .and_then(|path| path.split('/').next());
        // Anything else is made while the script runs, such as `@{name}`.
        names.extend(name.filter(|name| names::is_valid(name)));
    }
    names
}

/// The content of the string that a source starts with, if it does: `"a"`, `'a'`, `` `a` ``, `[[a]]` or `[=[a]=]`.
fn string_at_start(source: &str) -> Option<&str> {
    if let Some(quote) = source
        .chars()
        .next()
        .filter(|first| "\"'`".contains(*first))
    {
        let (text, _) = source[1..].split_once(quote)?;
        return Some(text).filter(|text| !text.contains('\n'));
    }
    let (level, rest) = source.strip_prefix('[')?.split_once('[')?;
    let is_level = level.chars().all(|character| character == '=');
    let (text, _) = rest.split_once(&format!("]{level}]"))?;
    is_level.then_some(text)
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
            local h = require([[@h/file]])
            local i = require[==[@i]==]
            local j = require("@required")
            local k = myrequire("@k")
            local l = require("./require('@l')")
        "#;
        assert_eq!(used_in(source), ["a", "b", "c", "h", "i", "required"]);
    }
}
