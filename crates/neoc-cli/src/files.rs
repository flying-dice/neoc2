use std::{
    env, fs, io,
    path::{MAIN_SEPARATOR, Path},
};

use luau_vm::Files;

/// The paths and sources of Lute's library, in the order of the paths.
const LIBRARY: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/library.rs"));

/// The files on the disk, and Lute's library, whose paths start with `@`.
pub struct FilesAndLibrary {
    current_directory: String,
}

impl FilesAndLibrary {
    pub fn new() -> io::Result<Self> {
        let path = env::current_dir()?;
        let path = path.to_str().ok_or_else(|| {
            let error = format!("the current directory is not UTF-8: {}", path.display());
            io::Error::new(io::ErrorKind::InvalidData, error)
        })?;
        let path = path.replace(MAIN_SEPARATOR, "/");
        Ok(Self {
            current_directory: path.trim_end_matches('/').to_owned(),
        })
    }
}

impl Files for FilesAndLibrary {
    fn current_directory(&self) -> &str {
        &self.current_directory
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
