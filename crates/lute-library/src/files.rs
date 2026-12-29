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

/// Whether a path would be of the library, also if there is no such file.
pub fn has_library_prefix(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"@")
}

/// Lute's library as one program offers it. The program decides that, and nothing that it runs.
#[derive(Clone, Copy)]
pub struct Library {
    /// If not, the methods give nothing.
    pub is_offered: bool,
}

impl Library {
    fn files(self) -> &'static [(&'static str, &'static str)] {
        if self.is_offered { LIBRARY } else { &[] }
    }

    /// For [`Files::library_with_types`](luau_vm::Files::library_with_types).
    pub fn with_types(self) -> &'static [(&'static str, &'static str)] {
        if self.is_offered {
            &LIBRARY_WITH_TYPES
        } else {
            &[]
        }
    }

    /// The path of this file as the library has it, and its source.
    pub fn find(self, path: &Path) -> Option<(&'static str, &'static str)> {
        let files = self.files();
        let index = files.binary_search_by_key(&path, |(file, _)| Path::new(file));
        Some(files[index.ok()?])
    }

    pub fn is_directory(self, path: &Path) -> bool {
        // In this order, what is in a folder comes right after the folder itself.
        let files = self.files();
        let index_after = files.partition_point(|(file, _)| Path::new(file) <= path);
        let next = files.get(index_after);
        next.is_some_and(|(file, _)| Path::new(file).starts_with(path))
    }

    /// Whether a file at `from` can use the alias `@name` for a folder of the library.
    pub fn offers_alias(self, name: &str, from: &Path) -> bool {
        // As in Lute, a script needs its own copy of the batteries. `@internal` is no part of Lute.
        let is_for_from = !["batteries", "internal"].contains(&name) || has_library_prefix(from);
        is_for_from && self.is_directory(Path::new(&format!("@{name}")))
    }

    /// The names of the modules that a script needs a permission for. Others of the library, such as `@std`, need none,
    /// because they reach the system only through these.
    pub fn modules_to_allow(self) -> Vec<String> {
        let files = self.files().iter();
        files
            .filter_map(|(file, _)| self.module_to_allow(file))
            .collect()
    }

    /// The module that a file is, if a script needs a permission for it.
    pub fn module_to_allow(self, file: &str) -> Option<String> {
        let name = file.strip_suffix(".luau")?;
        let name = name.strip_suffix("/init").unwrap_or(name);
        let is_of_lute = self.is_offered && name.starts_with("@lute/");
        is_of_lute.then(|| name.to_owned())
    }
}
