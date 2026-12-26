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

/// Where the native module with each name comes from, for all VMs of this run. People allow a module by its name, so no other one may have that
/// too.
#[derive(Clone, Default)]
pub struct NativeOrigins(Arc<Mutex<BTreeMap<String, Origin>>>);

struct Origin {
    /// Tells modules from each other: the folder without links, for a package without its version.
    place: PathBuf,
    /// The file with the types, as people get to see it.
    shown: String,
}

impl NativeOrigins {
    /// Fails if the name means a module from somewhere else already, whether or not scripts were allowed that one.
    fn add(&self, name: &str, origin: Origin) -> Result<(), String> {
        let mut origins = self.origins();
        let Some(known) = origins.get(name) else {
            origins.insert(name.to_owned(), origin);
            return Ok(());
        };
        if known.place == origin.place {
            return Ok(());
        }
        Err(format!(
            "there is another native module `{name}` already, from {}, and a permission is for one of them only",
            known.shown
        ))
    }

    /// The file by which scripts load the module with this name. `None` if no script has tried to.
    pub fn origin_of(&self, name: &str) -> Option<String> {
        self.origins().get(name).map(|origin| origin.shown.clone())
    }

    fn origins(&self) -> MutexGuard<'_, BTreeMap<String, Origin>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The library for this file with types, if it is one. Without any library, it is a file as any other. The module is called like
/// its folder, which for a package is the name of its repository.
///
/// This reserves the name for the module, also if scripts are not allowed it: fails if another one has it.
///
/// `types` must be a path without links, and `shown` is how errors name it.
pub fn find_next_to(
    types: &Path,
    shown: &Path,
    directory: &StartDirectory,
    origins: &NativeOrigins,
) -> Result<Option<NativeLibrary>, String> {
    if types.file_name().is_none_or(|name| name != files::TYPES) {
        return Ok(None);
    }
    let path = types.with_file_name(files::library());
    match directory.try_is_file(&path) {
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
    let (name, origin) = identify(types.parent().unwrap_or(types), shown);
    origins.add(&name, origin)?;
    Ok(Some(NativeLibrary {
        path,
        module_to_allow: name,
    }))
}

/// The name and the origin of the native module in this folder.
fn identify(folder: &Path, shown: &Path) -> (String, Origin) {
    let name = folder.file_name().unwrap_or_default();
    // The files of a package are in a folder inside the one with its version.
    let package = folder
        .parent()
        .and_then(neoc_packages::path_without_version);
    let origin = Origin {
        place: package.unwrap_or_else(|| folder.to_owned()),
        shown: shown.display().to_string(),
    };
    (name.to_string_lossy().into_owned(), origin)
}

/// `file` must be a full path: for a name alone, the system would look in folders of its own.
///
/// Limit: unlike other files, a library is not found by a path that is too long for the system, or through a folder that the user may
/// not search. The error says so.
pub fn load(file: &Path) -> Result<NativeModule, String> {
    // SAFETY: running the code of a library is what its user has allowed, and it can do anything a program can. The library is never unloaded.
    unsafe {
        let library = ManuallyDrop::new(open(file).map_err(|error| reason(&error))?);
        let entry = library.get::<Entry>(ENTRY).map_err(|_| {
            format!(
                "it has no `{ENTRY}`, so it was made for another version of neoc, or is no module"
            )
        })?;
        NativeModule::new(entry())
    }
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
