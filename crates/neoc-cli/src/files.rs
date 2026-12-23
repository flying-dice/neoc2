use std::{
    env, fs, io,
    path::{MAIN_SEPARATOR, Path},
};

use luau_vm::Files;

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
            current_directory: path.map(|path| {
                let path = path.replace(MAIN_SEPARATOR, "/");
                path.trim_end_matches('/').to_owned()
            }),
        }
    }
}

impl Files for FilesAndLibrary {
    fn current_directory(&self) -> Option<&str> {
        self.current_directory.as_deref()
    }

    fn is_file(&self, path: &str) -> bool {
        if is_in_library(path) {
            source(path).is_some()
        } else {
            Path::new(path).is_file()
        }
    }

    fn is_directory(&self, path: &str) -> bool {
        if is_in_library(path) {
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
        if is_in_library(path) {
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
            "batteries" if is_in_library(from) => Some("@batteries".to_owned()),
            _ => None,
        }
    }
}

fn is_in_library(path: &str) -> bool {
    path.starts_with('@')
}

fn source(path: &str) -> Option<&'static str> {
    let index = LIBRARY.binary_search_by_key(&path, |(file, _)| file).ok()?;
    Some(LIBRARY[index].1)
}
