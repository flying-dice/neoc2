//! Finds the files of scripts on the disk as `neoc` does, for any host of `luau_vm`.

mod native;
mod start_directory;

use std::{
    collections::BTreeSet,
    env, io,
    path::{Component, Path, PathBuf, is_separator},
};

use luau_vm::{Files, NativeLibrary, NativeModule};

pub use crate::{
    native::NativeOrigins,
    start_directory::{MAX_SOURCE_SIZE, StartDirectory},
};

/// The files on the disk. They are found from the directory in which the program has started.
///
/// It offers no aliases and needs no permission for a Luau file. A host with more than the disk wraps it, and
/// passes on to it what is about the disk.
pub struct Disk {
    start_directory: StartDirectory,
    native_origins: NativeOrigins,
    has_bare_packages: bool,
}

impl Disk {
    /// All VMs of a run get the same `native_origins`, or two of them could take one name for different native modules.
    pub fn new(start_directory: StartDirectory, native_origins: NativeOrigins) -> Self {
        Self {
            start_directory,
            native_origins,
            has_bare_packages: false,
        }
    }

    /// Lets scripts leave out the `@` of an alias, as [`Files::has_bare_packages`] says. Without this, they cannot.
    pub fn with_bare_packages(self) -> Self {
        Self {
            has_bare_packages: true,
            ..self
        }
    }

    pub fn start_directory(&self) -> &StartDirectory {
        &self.start_directory
    }

    /// The name of the script that the host runs, which must exist. As in Lute it is a relative path if `file` is one. `None` if the system does not say where
    /// it is, such as when the current directory was deleted.
    pub fn name_of_script(&self, file: &Path) -> Option<PathBuf> {
        let path = self.start_directory.path_of_script(file)?;
        let relative = file.is_relative().then(|| relative_name(file));
        // A `..` behind a link leads to where the system says, but only from the whole path.
        let relative = relative.filter(|name| self.locate(name).as_ref() == Some(&path));
        Some(relative.unwrap_or_else(|| self.name(&path)))
    }

    /// How errors show a file for people: as short as it can be.
    fn short_name(&self, file: &Path) -> PathBuf {
        let mut name = self.path_from_start(file).unwrap_or(file.to_owned());
        // A folder on the disk can have a name like the home folder, or like a module that is not on the disk, which starts with `@`.
        if name.starts_with("~") || name.as_os_str().as_encoded_bytes().starts_with(b"@") {
            name = Path::new(".").join(name);
        }
        with_slashes(name)
    }

    /// `None` for a file that is not in the directory in which neoc has started.
    fn path_from_start(&self, file: &Path) -> Option<PathBuf> {
        let start = self.start_directory.path();
        if let Ok(path) = file.strip_prefix(start) {
            return Some(path.to_owned());
        }
        // On Windows, a path without links starts in another way than others, with `\\?\`.
        let start = cfg!(windows).then(|| self.start_directory.real_path(start))?;
        Some(file.strip_prefix(start.ok()?).ok()?.to_owned())
    }

    /// As Lute's `typeofModule` reads it. Unlike [`Files::locate`], this knows no home folder and no library, and leaves each `..` to the system.
    fn as_written(&self, path: &Path) -> Option<PathBuf> {
        // Only a folder has such a path, and that has no source. A `Path` forgets how it ends.
        let bytes = path.as_os_str().as_encoded_bytes();
        let end = bytes.rsplit(|byte| is_separator(char::from(*byte))).next();
        // Windows takes away a `.` before it looks.
        if end == Some(b"") || cfg!(unix) && end == Some(b".") {
            return None;
        }
        if path.is_absolute() {
            return Some(path.to_owned());
        }
        Some(self.locate(&self.current_directory()?)?.join(path))
    }
}

impl Files for Disk {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        let name = match name.strip_prefix("~") {
            // On Windows, the part of `~/D:/shop` behind the `~` alone would lead to another drive.
            Ok(rest) if matches!(rest.components().next(), Some(Component::Prefix(_))) => {
                return None;
            }
            Ok(rest) => home_folder()?.join(rest),
            Err(_) => name.to_owned(),
        };
        // Unlike the system, Luau and Lute do not look where a link leads before a `..`.
        let path = without_parents(&self.start_directory.path().join(name));
        path.is_absolute().then_some(path)
    }

    fn current_directory(&self) -> Option<PathBuf> {
        env::current_dir().ok()
    }

    fn name(&self, file: &Path) -> PathBuf {
        with_slashes(file.to_owned())
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        // The system knows every way to write a path: links, upper and lower case, and drives.
        let is_file = self.start_directory.is_file(path);
        // It does not say the full path if that is too long. The one asked for tells the file from others then.
        let real_path = is_file.then(|| self.start_directory.real_path(path))?;
        Some(real_path.unwrap_or_else(|_| path.to_owned()))
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.start_directory.is_directory(path)
    }

    fn is_link(&self, path: &Path) -> bool {
        self.start_directory.is_link(path)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        self.start_directory.read(file)
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        native::find_and_reserve(
            file,
            |types| self.short_name(types),
            &self.start_directory,
            &self.native_origins,
        )
    }

    fn native_needs(&self, library: &Path) -> Result<BTreeSet<String>, String> {
        native::needs_of(library, &self.start_directory)
    }

    fn load_native(&self, library: &Path) -> Result<NativeModule, String> {
        native::load(library, &self.native_origins)
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }

    fn has_bare_packages(&self) -> bool {
        self.has_bare_packages
    }

    fn read_as_written(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read(&self.as_written(path).ok_or(io::ErrorKind::NotFound)?)
    }

    fn is_file_as_written(&self, path: &Path) -> bool {
        self.as_written(path)
            .is_some_and(|path| self.real_path(&path).is_some() && !self.is_link(&path))
    }

    /// The folder of an installed package. Or else a package that does not say what it needs would work in some projects,
    /// and get whatever they call by that name.
    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        let mut folders = file.ancestors().skip(1);
        folders
            .find(|folder| neoc_packages::is_package(folder))
            .map(Path::to_owned)
    }
}

/// Starts with `./` or `../`, as in Lute. Without that it could be of the library, or in the home folder.
fn relative_name(file: &Path) -> PathBuf {
    let mut name = PathBuf::from(".");
    for part in file.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if name == Path::new(".") => name = part.as_os_str().into(),
            Component::ParentDir if !name.ends_with("..") => _ = name.pop(),
            part => name.push(part),
        }
    }
    with_slashes(name)
}

/// As Lute shows a path on Windows.
fn with_slashes(path: PathBuf) -> PathBuf {
    match path.to_str() {
        // Windows takes no `/` in a path that starts like this.
        Some(path) if cfg!(windows) && !path.starts_with(r"\\?\") => path.replace('\\', "/").into(),
        _ => path,
    }
}

/// `None` also for an empty or relative `HOME`, which would lead into the current directory.
pub fn home_folder() -> Option<PathBuf> {
    env::home_dir().filter(|home| home.is_absolute())
}

/// The path without any `..`, which leads out of the folder before it, also if that is a link. Above a root it stays
/// in it, as for the system and in Lute, so `/../shop` is `/shop`.
fn without_parents(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            result.pop();
        } else {
            result.push(part);
        }
    }
    result
}
