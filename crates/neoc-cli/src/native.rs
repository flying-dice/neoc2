//! Loads the libraries of native modules.

use std::{
    collections::BTreeMap,
    error::Error as _,
    mem::ManuallyDrop,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use libloading::Library;
use luau_vm::{NativeLibrary, NativeModule};
use neoc_module::{
    files,
    interface::{ENTRY, Entry},
};

use crate::start_directory::StartDirectory;

/// Which native module each name means, for all VMs of this run. People allow a module by its name, so no other one may have that
/// too.
#[derive(Clone, Default)]
pub struct NativeModules(Arc<Mutex<BTreeMap<String, String>>>);

impl NativeModules {
    /// Fails if the name means a module from somewhere else already, whether or not scripts were allowed that one.
    fn add(&self, name: &str, origin: String) -> Result<(), String> {
        let mut origins = self.origins();
        let known = origins.entry(name.to_owned()).or_insert(origin.clone());
        if *known == origin {
            return Ok(());
        }
        Err(format!(
            "this one is from {origin}, but there is a native module `{name}` from {known} already, and a permission is \
             for one of them only"
        ))
    }

    /// Where the module with this name comes from, such as `github.com/example/pears`. `None` if no script has asked for one.
    pub fn origin_of(&self, name: &str) -> Option<String> {
        self.origins().get(name).cloned()
    }

    fn origins(&self) -> MutexGuard<'_, BTreeMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The library for this file with types, if it is one. Without any library, it is a file as any other. The module is called like
/// its folder, which for a package is the name of its repository.
///
/// `types` must be a path without links, and `shown` is how errors name it.
pub fn find_next_to(
    types: &Path,
    shown: &Path,
    directory: &StartDirectory,
    modules: &NativeModules,
) -> Result<Option<NativeLibrary>, String> {
    if types.file_name().is_none_or(|name| name != files::TYPES) {
        return Ok(None);
    }
    let path = types.with_file_name(files::library());
    match directory.look_for_file(&path) {
        Ok(true) => {}
        Ok(false) => {
            let mut libraries = files::LIBRARIES.iter();
            if libraries.any(|library| directory.is_file(&types.with_file_name(library))) {
                return Err(
                    "it is for another system. `neoc install` gets the one for this system".into(),
                );
            }
            return Ok(None);
        }
        Err(error) => return Err(error.to_string()),
    }
    let folder = types.parent();
    let name = folder.and_then(Path::file_name).unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    let repository = folder
        .and_then(Path::parent)
        .and_then(neoc_packages::repository_of);
    let origin = repository.unwrap_or_else(|| shown.display().to_string());
    modules.add(&name, origin)?;
    Ok(Some(NativeLibrary {
        path,
        module_to_allow: name,
    }))
}

/// Limit: unlike other files, a library is not found by a path that is too long for the system, or through a folder that the user may
/// not search. The error says so.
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
