//! Loads the libraries of native modules.

use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error as _,
    mem::ManuallyDrop,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use libloading::Library;
use luau_vm::{
    NativeLibrary, NativeModule, count_held_by_library, flush_library_at_the_end,
    release_library_at_exit,
};
use neoc_module::{
    files,
    interface::{
        ENTRY, Entry, FLUSH_ENTRY, FlushEntry, HELD_ENTRY, HeldEntry, RELEASE_ENTRY, ReleaseEntry,
        TYPES_ENTRY, TypesEntry, v2,
    },
};
use neoc_packages::luau_data::{self, Table, Value};

use crate::{start_directory::StartDirectory, without_parents};

/// Where the native module with each name comes from, for all VMs of this run. `--allow` and `NEOC_ALLOW` allow a module by its name alone, so no
/// module from another place may have that too.
#[derive(Clone, Default)]
pub struct NativeOrigins(Arc<Mutex<Known>>);

#[derive(Default)]
struct Known {
    modules: BTreeMap<String, Origin>,
    /// The types that each library must have been built with, by its path, if [`files::LOCATION`] has led to it.
    types: BTreeMap<PathBuf, u64>,
}

struct Origin {
    place: Place,
    /// The file with the types, as people get to see it.
    shown: String,
    /// Each file with types that this name was found for, with [`source_of`] its folder. An answer at the terminal is for one
    /// source, but one [`Place`] can have several.
    sources: BTreeSet<(String, Vec<u8>)>,
}

/// Tells modules from each other. The paths are without links.
#[derive(PartialEq)]
enum Place {
    /// As [`neoc_packages::path_without_version`] gives it, so all versions are one module. neoc never makes a folder with this path. One that
    /// somebody else made there is a [`Self::Folder`], and no version of the package.
    Package(PathBuf),
    Folder(PathBuf),
}

impl NativeOrigins {
    /// Fails if the name means a module from somewhere else already, whether or not scripts were allowed that one.
    fn add(&self, name: &str, origin: Origin) -> Result<(), String> {
        let origins = &mut self.known().modules;
        let Some(known) = origins.get_mut(name) else {
            origins.insert(name.to_owned(), origin);
            return Ok(());
        };
        if known.place == origin.place {
            known.sources.extend(origin.sources);
            return Ok(());
        }
        Err(format!(
            "there is another native module `{name}` already, from {}, and a permission is for one of them only",
            known.shown
        ))
    }

    /// The source of the module with this name whose file with types is shown like this. `None` if two are.
    pub fn source_of(&self, name: &str, shown: &str) -> Option<Vec<u8>> {
        let known = self.known();
        let sources = known.modules.get(name)?.sources.iter();
        let mut found = sources.filter(|(other, _)| other == shown);
        let (_, source) = found.next()?;
        found.next().is_none().then(|| source.clone())
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The library for this file with types, if it is one. Without any library, it is a file as any other. The module is called like
/// its folder, which for a package is the name of its repository in lower case.
///
/// This reserves the name for the module, also if scripts are not allowed it: fails if another one has it, or if it looks like one of neoc's
/// own modules.
///
/// `types` must be a path without links, and `show` says how errors name it.
pub fn find_and_reserve(
    types: &Path,
    show: impl FnOnce(&Path) -> PathBuf,
    directory: &StartDirectory,
    origins: &NativeOrigins,
) -> Result<Option<NativeLibrary>, String> {
    if types.file_name().is_none_or(|name| name != files::TYPES) {
        return Ok(None);
    }
    let installed = types.with_file_name(files::library());
    let is_installed = directory.try_is_file(&installed);
    let (path, built_with) = if is_installed.map_err(|error| error.to_string())? {
        (installed, None)
    } else if let Some((path, built_with)) = find_built(types, directory)? {
        (path, Some(built_with))
    } else {
        let mut libraries = files::LIBRARIES.iter();
        if libraries.any(|library| directory.is_file(&types.with_file_name(library))) {
            return Err(
                "it is for another system. `neoc install` gets the one for this system".into(),
            );
        }
        return Ok(None);
    };
    let folder = types.parent().unwrap_or(types);
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    if name.starts_with('@') {
        return Err(format!(
            "its folder is called `{name}`, and only neoc's own modules have names with an `@` in front"
        ));
    }
    let shown = show(types).display().to_string();
    let place = place_of(folder);
    let sources = BTreeSet::from([(shown.clone(), source_of(folder, &place))]);
    let origin = Origin {
        place,
        shown: shown.clone(),
        sources,
    };
    origins.add(&name, origin)?;
    if let Some(built_with) = built_with {
        origins.known().types.insert(path.clone(), built_with);
    }
    Ok(Some(NativeLibrary {
        path,
        module_to_allow: name.into_owned(),
        origin: shown,
    }))
}

/// The library that cargo has built for these types, and their number. [`files::LOCATION`] says more.
///
/// It can name any file of the system, so it counts for nothing in a package: what `neoc install` gets has its libraries with it.
fn find_built(types: &Path, directory: &StartDirectory) -> Result<Option<(PathBuf, u64)>, String> {
    let is_packages = |part: Component<'_>| part.as_os_str() == neoc_packages::PACKAGES;
    let location = types.with_file_name(files::LOCATION);
    if types.components().any(is_packages) || !directory.is_file(&location) {
        return Ok(None);
    }
    let text = directory
        .read(&location)
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8(text).unwrap_or_default();
    let mut lines = text.lines();
    let path = lines.next().filter(|path| !path.is_empty());
    let number = lines
        .next()
        .and_then(|line| u64::from_str_radix(line, 16).ok());
    let (Some(path), Some(number)) = (path, number) else {
        return Err(format!("its file {} is broken. {BUILD}", files::LOCATION));
    };
    let path = without_parents(&types.with_file_name(path));
    if !directory.is_file(&path) {
        return Err(format!(
            "its library {} is not there. {BUILD}",
            path.display()
        ));
    }
    Ok(Some((path, number)))
}

const BUILD: &str = "Run `cargo build` in its project, and see what that says";

fn place_of(folder: &Path) -> Place {
    // The files of a package are in a folder inside the one with its version, which has the name of the package too. Any other folder in there
    // is not from `neoc install`.
    let package = folder
        .parent()
        .and_then(neoc_packages::path_without_version)
        .filter(|package| package.file_name() == folder.file_name());
    package.map_or_else(|| Place::Folder(folder.to_owned()), Place::Package)
}

/// What tells where the module in this folder is from, for an answer at the terminal. All releases of a repository are one source.
/// Any other folder is its own, so a package from elsewhere with another content is another source: its path has its id.
fn source_of(folder: &Path, place: &Place) -> Vec<u8> {
    let is_release = folder.parent().is_some_and(neoc_packages::is_release);
    let (kind, path): (&[u8], _) = match place {
        Place::Package(package) if is_release => (b"release\0", package.as_path()),
        _ => (b"folder\0", folder),
    };
    [kind, path.as_os_str().as_encoded_bytes()].concat()
}

/// What the manifest next to the library lists as `needs`.
///
/// `neoc install` puts a native module only next to a manifest that it has read. So in a package from there, one that is missing or broken is
/// an error. Limit: any other folder never needed one, and it can be a program that only Lute runs. So there, one that neoc cannot read
/// says nothing, and what neoc finds in the library is the last word.
pub fn needs_of(library: &Path, directory: &StartDirectory) -> Result<BTreeSet<String>, String> {
    let failed = |error: String| format!("{}: {error}", luau_data::FILE);
    let manifest = read_manifest(library, directory);
    if is_installed(library, directory) {
        let checked = manifest.as_ref().map_err(Clone::clone);
        checked.and_then(expect_systems).map_err(|error| {
            failed(format!(
                "{error}. Delete the folder {} and run `neoc install`",
                neoc_packages::PACKAGES
            ))
        })?;
    }
    let native = manifest.as_ref().ok().and_then(native_in);
    native.map_or_else(
        || Ok(BTreeSet::new()),
        |native| luau_data::needs(native).map_err(failed),
    )
}

fn native_in(manifest: &Table) -> Option<&Table> {
    manifest.get("native").and_then(Value::table)
}

/// `neoc install` puts no library into a package that names no systems.
fn expect_systems(manifest: &Table) -> Result<(), String> {
    let native = native_in(manifest).ok_or("it has no table `native`")?;
    luau_data::systems(native).map(drop)
}

fn read_manifest(library: &Path, directory: &StartDirectory) -> Result<Table, String> {
    let manifest = directory.read(&library.with_file_name(luau_data::FILE));
    let text = String::from_utf8(manifest.map_err(|error| error.to_string())?);
    luau_data::parse(&text.map_err(|_| "it is not UTF-8")?)
}

/// Whether `neoc install` has put the library there. Its record is next to the folder with the files. Elsewhere, a file with that name can be
/// from any other program.
fn is_installed(library: &Path, directory: &StartDirectory) -> bool {
    let Some(folder) = library.parent() else {
        return false;
    };
    let is_in_package = matches!(place_of(folder), Place::Package(_));
    is_in_package && directory.is_file(&folder.with_file_name(neoc_packages::RECORD))
}

/// `file` must be a full path: for a name alone, the system would look in folders of its own.
///
/// Limit: unlike other files, a library is not found by a path that is too long for the system, or through a folder that the user may
/// not search. The error says so.
///
/// Fails if the types were written for another build of the library, as far as `origins` knows.
pub fn load(file: &Path, origins: &NativeOrigins) -> Result<NativeModule, String> {
    let types = origins.known().types.get(file).copied();
    // SAFETY: running the code of a library is what its user has allowed, and it can do anything a program can. The library is never unloaded.
    unsafe {
        let library = ManuallyDrop::new(open(file).map_err(|error| reason(&error))?);
        if let Some(types) = types {
            let entry = library.get::<TypesEntry>(TYPES_ENTRY);
            if !entry.is_ok_and(|entry| entry() == types) {
                return Err(format!(
                    "it was built with other types than those in {}, as after a build that failed. {BUILD}",
                    files::TYPES
                ));
            }
        }
        // A library with this has `ENTRY` too, for an older neoc.
        let module = if let Ok(entry) = library.get::<v2::Entry>(v2::ENTRY) {
            NativeModule::new_v2(entry())?
        } else {
            let entry = library.get::<Entry>(ENTRY).map_err(|_| {
                format!(
                    "it has no `{ENTRY}`, so it was made for another version of neoc, or is no module"
                )
            })?;
            NativeModule::new(entry())?
        };
        // Optional, so that its objects are collected in time.
        if let Ok(entry) = library.get::<HeldEntry>(HELD_ENTRY)
            && let Some(held) = entry().as_ref()
        {
            count_held_by_library(held);
        }
        // Optional, so that what it has queued gets out before the program ends. The library is never unloaded.
        if let Ok(flush) = library.get::<FlushEntry>(FLUSH_ENTRY) {
            flush_library_at_the_end(*flush);
        }
        // Optional, so that what it has open for a VM is closed before `exit` waits for anything.
        if let Ok(release) = library.get::<ReleaseEntry>(RELEASE_ENTRY) {
            release_library_at_exit(*release);
        }
        Ok(module)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// As two folders can be whose names are no text, because each strange letter is shown as the same one.
    #[test]
    fn sources_that_are_shown_alike_are_none() {
        let origins = NativeOrigins::default();
        let add = |source: &[u8]| {
            let shown = "pears/native.luau".to_owned();
            let origin = Origin {
                place: Place::Package("pears".into()),
                shown: shown.clone(),
                sources: BTreeSet::from([(shown, source.to_vec())]),
            };
            origins.add("pears", origin).unwrap();
            origins.source_of("pears", "pears/native.luau")
        };
        assert_eq!(add(b"one"), Some(b"one".to_vec()));
        assert_eq!(add(b"one"), Some(b"one".to_vec()));
        assert_eq!(add(b"other"), None);
    }
}
