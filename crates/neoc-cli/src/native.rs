//! Loads the libraries of native modules.

use std::{
    error::Error as _,
    io::{self, ErrorKind},
    mem::ManuallyDrop,
    path::{Path, PathBuf},
};

use libloading::Library;
use luau_vm::NativeModule;
use neoc_module::{
    files,
    interface::{ENTRY, Entry},
};

/// The library for this file with types, if it is one. Without any library, it is a file as any other.
///
/// `find` gives the path by which the system finds a file.
pub fn find_next_to(
    types: &Path,
    find: impl Fn(&Path) -> io::Result<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    if types.file_name().is_none_or(|name| name != files::TYPES) {
        return Ok(None);
    }
    match find(&types.with_file_name(files::library())) {
        Ok(library) => return Ok(Some(library)),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }
    let mut libraries = files::LIBRARIES.iter();
    if libraries.any(|library| find(&types.with_file_name(library)).is_ok()) {
        return Err("it is for another system. `neoc install` gets the one for this system".into());
    }
    Ok(None)
}

pub fn load(file: &Path) -> Result<NativeModule, String> {
    // SAFETY: running the code of a library is what its user has allowed, and it can do anything a program can. The library is never unloaded.
    unsafe {
        let library = ManuallyDrop::new(open(&with_folder(file)).map_err(|error| reason(&error))?);
        let entry = library.get::<Entry>(ENTRY).map_err(|_| {
            format!(
                "it has no `{ENTRY}`, so it was made for another version of neoc, or is no module"
            )
        })?;
        NativeModule::new(entry())
    }
}

/// `file` is only a name if the current directory is not known. A system would look for that in folders of its own, but not with
/// `.` before it.
fn with_folder(file: &Path) -> PathBuf {
    Path::new(".").join(file)
}

/// What the system says, if it says something. The error itself only says that a library was not opened.
fn reason(error: &libloading::Error) -> String {
    let reason = error.source();
    reason.map_or_else(|| error.to_string(), ToString::to_string)
}

/// Finds out now if a function that the library needs is missing. Later, that would end the process.
#[cfg(unix)]
unsafe fn open(file: &Path) -> Result<Library, libloading::Error> {
    use libloading::os::unix::{self, RTLD_LOCAL, RTLD_NOW};

    // SAFETY: as in `load`.
    unsafe { unix::Library::open(Some(file), RTLD_NOW | RTLD_LOCAL).map(Library::from) }
}

#[cfg(windows)]
unsafe fn open(file: &Path) -> Result<Library, libloading::Error> {
    // SAFETY: as in `load`.
    unsafe { Library::new(file) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_is_never_a_name_alone() {
        let library = with_folder(Path::new("native.so"));
        assert!(library.starts_with("."));
        let absolute = std::env::current_dir().unwrap().join("native.so");
        assert_eq!(with_folder(&absolute), absolute);
    }
}
