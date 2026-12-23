use std::{
    env, fs, io, iter,
    path::{MAIN_SEPARATOR, Path},
};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

use luau_vm::{Files, is_virtual};

/// The paths and sources of Lute's library, in the order of the paths.
const LIBRARY: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/library.rs"));

/// The files on the disk, and Lute's library, whose paths start with `@`.
pub struct FilesAndLibrary {
    /// `None` if it was deleted, or if its path is not UTF-8.
    current_directory: Option<String>,
}

impl FilesAndLibrary {
    pub fn new() -> Self {
        let path = env::current_dir().ok();
        let path = path.as_deref().and_then(Path::to_str);
        Self {
            current_directory: path.map(|path| path.replace(MAIN_SEPARATOR, "/")),
        }
    }
}

impl Files for FilesAndLibrary {
    fn current_directory(&self) -> Option<&str> {
        self.current_directory.as_deref()
    }

    fn is_file(&self, path: &str) -> bool {
        if is_virtual(path) {
            source(path).is_some()
        } else {
            Path::new(path).is_file()
        }
    }

    fn is_directory(&self, path: &str) -> bool {
        if is_virtual(path) {
            let folder = format!("{path}/");
            let next = LIBRARY.partition_point(|(file, _)| *file < folder.as_str());
            LIBRARY
                .get(next)
                .is_some_and(|(file, _)| file.starts_with(&folder))
        } else {
            Path::new(path).is_dir()
        }
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        if is_virtual(path) {
            let source = source(path).ok_or(io::ErrorKind::NotFound)?;
            Ok(source.into())
        } else {
            fs::read(path)
        }
    }

    fn alias(&self, name: &str, from: &str) -> Option<String> {
        match name {
            "lute" | "std" => Some(format!("@{name}")),
            // As in Lute, a script needs its own copy of the batteries.
            "batteries" if is_virtual(from) => Some("@batteries".to_owned()),
            _ => None,
        }
    }

    /// The path with each name in lower case that leads to the same place that way. One disk can be in a
    /// folder of another, so that only some names do.
    fn identity(&self, path: &str) -> String {
        if is_virtual(path) {
            return path.to_owned();
        }
        // A server alone is no folder, so `//server/share/` counts as one name.
        let root_end = if path.starts_with("//") {
            let end = path.match_indices('/').nth(3);
            end.map_or(path.len(), |(end, _)| end + 1)
        } else {
            0
        };
        let (root, rest) = path.split_at(root_end);
        let mut identity = String::new();
        for name in iter::once(root).chain(rest.split_inclusive('/')) {
            let spelled = format!("{identity}{name}");
            let lower_case = format!("{identity}{}", name.to_lowercase());
            let is_same = spelled == lower_case || is_same_file(&spelled, &lower_case);
            identity = if is_same { lower_case } else { spelled };
        }
        identity
    }
}

/// Whether two paths that differ only in upper and lower case lead to one place. On Unix a link to a file
/// is a place of its own. One to a folder, which has a `/` at its end here, is the folder behind it.
#[cfg(unix)]
fn is_same_file(a: &str, b: &str) -> bool {
    // Not `canonicalize`, which can keep the spelling that it gets.
    let place = |path| fs::symlink_metadata(path).map(|file| (file.dev(), file.ino()));
    matches!((place(a), place(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(not(unix))]
fn is_same_file(a: &str, b: &str) -> bool {
    // On Windows this gives the spelling on the disk.
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

fn source(path: &str) -> Option<&'static str> {
    let index = LIBRARY.binary_search_by_key(&path, |(file, _)| file).ok()?;
    Some(LIBRARY[index].1)
}
