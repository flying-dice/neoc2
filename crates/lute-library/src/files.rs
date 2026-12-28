//! The files of the library. Their paths start with `@`, so that they are apart from those on a disk.

use std::{path::Path, sync::LazyLock};

/// The paths and sources, in the order of the paths.
const LIBRARY: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/library.rs"));

/// What Luau's type checker reads instead of our own `@lute`.
const DEFINITIONS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/definitions.rs"));

static LIBRARY_WITH_TYPES: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| {
    let is_same =
        |(file, _): &&(&str, _)| !file.starts_with("@lute/") && !file.starts_with("@internal/");
    let same = LIBRARY.iter().filter(is_same);
    same.chain(DEFINITIONS).copied().collect()
});

/// For [`Files::library_with_types`](luau_vm::Files::library_with_types).
pub fn with_types() -> &'static [(&'static str, &'static str)] {
    &LIBRARY_WITH_TYPES
}

/// Whether a path would be of the library, also if there is no such file.
pub fn has_library_prefix(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"@")
}

/// The path of this file as the library has it, and its source.
pub fn find(path: &Path) -> Option<(&'static str, &'static str)> {
    let index = LIBRARY.binary_search_by_key(&path, |(file, _)| Path::new(file));
    Some(LIBRARY[index.ok()?])
}

pub fn is_directory(path: &Path) -> bool {
    // In this order, what is in a folder comes right after the folder itself.
    let index_after = LIBRARY.partition_point(|(file, _)| Path::new(file) <= path);
    let next = LIBRARY.get(index_after);
    next.is_some_and(|(file, _)| Path::new(file).starts_with(path))
}

/// Whether a file at `from` can use the alias `@name` for a folder of the library.
pub fn is_offered(name: &str, from: &Path) -> bool {
    // As in Lute, a script needs its own copy of the batteries. `@internal` is no part of Lute.
    let is_offered = !["batteries", "internal"].contains(&name) || has_library_prefix(from);
    is_offered && is_directory(Path::new(&format!("@{name}")))
}

/// The names of the modules that a script needs a permission for. Others of the library, such as `@std`, need none,
/// because they reach the system only through these.
pub fn modules_to_allow() -> Vec<String> {
    let files = LIBRARY.iter();
    files
        .filter_map(|(file, _)| module_to_allow(file))
        .collect()
}

/// The module that a file is, if a script needs a permission for it.
pub fn module_to_allow(file: &str) -> Option<String> {
    let name = file.strip_suffix(".luau")?;
    let name = name.strip_suffix("/init").unwrap_or(name);
    name.starts_with("@lute/").then(|| name.to_owned())
}
