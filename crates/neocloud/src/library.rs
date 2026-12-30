//! The modules of Lute that apps get, as files in this program. Their paths start with `@`, so that they are apart from those of an app.
//!
//! Those in `luau/lute` are NeoCloud's own, on functions of the VM and of this crate. Those of `@std` are Lute's, unchanged, and only in a program that was built with them: BUNDLE.md. `LICENSE-LUTE` is for both.

use std::{ffi::CStr, path::Path};

use luau_vm::{Module, Offer};

macro_rules! files {
    ($($path:literal)*) => {
        &[$((concat!("@", $path), include_str!(concat!("../luau/", $path)))),*]
    };
}

/// In place of the modules of `@std` that load one that apps do not get. So an app hears which one that is.
macro_rules! files_that_need {
    ($($path:literal needs $module:literal)*) => {
        &[$((concat!("@", $path), concat!("return require(\"", $module, "\")"))),*]
    };
}

type Files = &'static [(&'static str, &'static str)];

const OFFERED: Files = files! {
    "internal/arguments.luau"
    "internal/errors.luau"
    "lute/crypto.luau"
    "lute/net/client.luau"
    "lute/net/init.luau"
    "lute/net/server.luau"
    "lute/task.luau"
    "lute/time.luau"
    "lute/vm.luau"
};

/// The modules of `@std` that apps get. `build.rs` has their names and writes this list, which is empty in a build without them.
const BUNDLED: Files = include!(concat!(env!("OUT_DIR"), "/bundled.rs"));

/// Only their names are here, so that an app hears that it cannot have them. The permission is asked for before any of them runs.
const REFUSED: Files = &[
    ("@lute/fs.luau", ""),
    ("@lute/io.luau", ""),
    ("@lute/luau.luau", ""),
    ("@lute/process.luau", ""),
    ("@lute/system.luau", ""),
];

const NEED_REFUSED: Files = files_that_need! {
    "std/fs.luau" needs "@lute/fs"
    "std/io.luau" needs "@lute/io"
    "std/luau.luau" needs "@lute/luau"
    "std/path/init.luau" needs "@lute/system"
    "std/path/posix/init.luau" needs "@lute/process"
    "std/path/win32/init.luau" needs "@lute/process"
    "std/process.luau" needs "@lute/process"
    "std/syntax/init.luau" needs "@lute/luau"
    "std/syntax/parser.luau" needs "@lute/luau"
    "std/syntax/printer.luau" needs "@lute/luau"
    "std/syntax/query.luau" needs "@lute/luau"
    "std/syntax/types.luau" needs "@lute/luau"
    "std/syntax/utils/init.luau" needs "@lute/luau"
    "std/syntax/utils/trivia.luau" needs "@lute/luau"
    "std/syntax/visitor.luau" needs "@lute/luau"
    "std/system/init.luau" needs "@lute/system"
    "std/system/platform.luau" needs "@lute/system"
    "std/test/runner.luau" needs "@lute/process"
};

/// Whether a path would be of the library, also if there is no such file.
pub fn has_library_prefix(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"@")
}

/// The library, for apps that get it and for those that do not.
#[derive(Clone, Copy)]
pub struct Library {
    /// If not, the methods give nothing.
    pub is_offered: bool,
}

impl Library {
    fn files(self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let files = [OFFERED, BUNDLED, REFUSED, NEED_REFUSED];
        let files = files.into_iter().flatten().copied();
        files.filter(move |_| self.is_offered)
    }

    /// The path of this file as the library has it, and its source.
    pub fn find(self, path: &Path) -> Option<(&'static str, &'static str)> {
        self.files().find(|(file, _)| Path::new(file) == path)
    }

    pub fn is_directory(self, path: &Path) -> bool {
        self.files().any(|(file, _)| {
            let file = Path::new(file);
            file != path && file.starts_with(path)
        })
    }

    /// Whether a file at `from` can use the alias `@name` for a folder of the library.
    pub fn offers_alias(self, name: &str, from: &Path) -> bool {
        // `@internal` is no part of Lute.
        let is_for_from = name != "internal" || has_library_prefix(from);
        is_for_from && self.is_directory(Path::new(&format!("@{name}")))
    }

    /// The module that a file is, if a script needs a permission for it. Those of `@std` need none, because they reach the system only through these.
    pub fn module_to_allow(self, file: &str) -> Option<String> {
        let name = file.strip_suffix(".luau")?;
        let name = name.strip_suffix("/init").unwrap_or(name);
        let is_of_lute = self.is_offered && name.starts_with("@lute/");
        is_of_lute.then(|| name.to_owned())
    }
}

/// One with these functions and nothing else.
pub const fn module(name: &'static CStr, functions: fn() -> Vec<Offer>) -> Module {
    Module {
        name,
        functions,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without `--!optimize 1`, Luau can put a function where it is called, and then `error` with a level names another line.
    #[test]
    fn our_own_files_are_not_optimized_further() {
        for (file, source) in OFFERED {
            assert!(source.starts_with("--!strict\n--!optimize 1\n"), "{file}");
        }
    }

    #[test]
    fn a_build_has_the_bundle_only_if_it_was_given_one() {
        assert_eq!(BUNDLED.len(), if cfg!(neocloud_bundle) { 17 } else { 0 });
        let library = Library { is_offered: true };
        for name in ["json", "path/types", "test/init", "time/init"] {
            let path = format!("@std/{name}.luau");
            let is_there = library.find(Path::new(&path)).is_some();
            assert_eq!(is_there, cfg!(neocloud_bundle), "{path}");
        }
    }

    #[test]
    fn every_build_names_what_a_module_of_std_lacks() {
        let library = Library { is_offered: true };
        assert!(library.offers_alias("std", Path::new("main.luau")));
        for (file, source) in NEED_REFUSED {
            // Also not from the bundle, which has files with these names.
            assert_eq!(library.find(Path::new(file)), Some((*file, *source)));
            assert!(source.starts_with("return require(\"@lute/"), "{file}");
        }
    }
}
