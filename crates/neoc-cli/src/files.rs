use std::{
    env, io,
    path::{self, Component, Path, PathBuf, is_separator},
    sync::LazyLock,
};

use luau_vm::{Files, NativeLibrary, NativeModule};

use crate::{
    native::{self, NativeOrigins},
    sources::Sources,
    start_directory::StartDirectory,
    stdio,
};

/// The paths and sources of Lute's library, in the order of the paths.
const LIBRARY: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/library.rs"));

/// What Luau's type checker reads instead of our own `@lute`.
const DEFINITIONS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/definitions.rs"));

static LIBRARY_WITH_TYPES: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| {
    let is_same =
        |(file, _): &&(&str, _)| !file.starts_with("@lute/") && !file.starts_with("@internal/");
    let same = LIBRARY.iter().filter(is_same);
    same.chain(DEFINITIONS).copied().collect()
});

/// The files on the disk, and Lute's library, whose paths start with `@`.
pub struct FilesAndLibrary {
    start_directory: StartDirectory,
    /// Keeps the sources of scripts, so that a question can show the line of one. `None` if neoc cannot ask.
    sources: Option<Sources>,
    native_origins: NativeOrigins,
}

impl FilesAndLibrary {
    pub fn new(sources: Option<Sources>, native_origins: NativeOrigins) -> Self {
        Self {
            start_directory: StartDirectory::of_process(),
            sources,
            native_origins,
        }
    }

    /// For a VM from `vm.create`. neoc never asks there, so no question needs the sources.
    pub fn without_sources(start_directory: StartDirectory, native_origins: NativeOrigins) -> Self {
        Self {
            start_directory,
            sources: None,
            native_origins,
        }
    }

    pub fn start_directory(&self) -> &StartDirectory {
        &self.start_directory
    }

    /// How errors show a file for people: as short as it can be.
    fn short_name(&self, file: &Path) -> PathBuf {
        let mut name = self.path_from_start(file).unwrap_or(file.to_owned());
        // A folder on the disk can have a name like one of the library, or like the home folder.
        if name.starts_with("~") || has_library_prefix(&name) {
            name = Path::new(".").join(name);
        }
        with_slashes(name)
    }

    /// The name of the script that neoc runs, which must exist. As in Lute it is a relative path if `file` is one. `None` if the system does not say where
    /// it is, such as when the current directory was deleted.
    pub fn name_of_script(&self, file: &Path) -> Option<PathBuf> {
        let path = self.path_of_script(file)?;
        let relative = file.is_relative().then(|| relative_name(file));
        // A `..` behind a link leads to where the system says, but only from the whole path.
        let relative = relative.filter(|name| self.locate(name).as_ref() == Some(&path));
        Some(relative.unwrap_or_else(|| self.name(&path)))
    }

    /// Where the system finds this script, which must exist. `None` if it does not say, such as when the current
    /// directory was deleted.
    ///
    /// Links stay in the path, as in Lute, so that a script finds the files next to the link. Only a `..` can lead
    /// out of the folder behind a link, to where the path without it does not lead.
    pub fn path_of_script(&self, file: &Path) -> Option<PathBuf> {
        // On Windows this leaves no `..`, because that system does not look at links first.
        let mut result = PathBuf::new();
        for part in path::absolute(file).ok()?.components() {
            if part != Component::ParentDir {
                result.push(part);
                continue;
            }
            let parent_by_name = result.parent().unwrap_or(&result);
            let parent_by_system = result.join(part);
            result = if self
                .start_directory
                .are_one_folder(parent_by_name, &parent_by_system)
            {
                parent_by_name.to_owned()
            } else {
                self.keep_links(&result, &parent_by_system)?
            };
        }
        Some(result)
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

    /// The real path of this folder, but with the links of the longest part of `path` that leads to it or around it.
    fn keep_links(&self, path: &Path, folder: &Path) -> Option<PathBuf> {
        let real_path = |path| self.start_directory.real_path(path).ok();
        let real_folder = real_path(folder)?;
        path.ancestors().find_map(|around| {
            let rest = real_folder.strip_prefix(real_path(around)?).ok()?;
            Some(around.join(rest))
        })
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

impl Files for FilesAndLibrary {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        if has_library_prefix(name) {
            return Some(name.to_owned());
        }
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
        if has_library_prefix(path) {
            // On Windows the path asked for can have a `\` in it.
            library_file(path).map(|(file, _)| file.into())
        } else {
            // The system knows every way to write a path: links, upper and lower case, and drives.
            let is_file = self.start_directory.is_file(path);
            // It does not say the full path if that is too long. The one asked for tells the file from others then.
            let real_path = is_file.then(|| self.start_directory.real_path(path))?;
            Some(real_path.unwrap_or_else(|_| path.to_owned()))
        }
    }

    fn is_directory(&self, path: &Path) -> bool {
        if has_library_prefix(path) {
            // In this order, what is in a folder comes right after the folder itself.
            let index_after = LIBRARY.partition_point(|(file, _)| Path::new(file) <= path);
            let next = LIBRARY.get(index_after);
            next.is_some_and(|(file, _)| Path::new(file).starts_with(path))
        } else {
            self.start_directory.is_directory(path)
        }
    }

    fn is_link(&self, path: &Path) -> bool {
        !has_library_prefix(path) && self.start_directory.is_link(path)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        if has_library_prefix(file) {
            let (_, source) = library_file(file).ok_or(io::ErrorKind::NotFound)?;
            Ok(source.into())
        } else {
            self.start_directory.read(file)
        }
    }

    fn note_source(&self, name: &Path, source: &[u8]) {
        if let Some(sources) = &self.sources {
            sources.add(name, source);
        }
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        if has_library_prefix(file) {
            return Ok(None);
        }
        native::find_and_reserve(
            file,
            |types| self.short_name(types),
            &self.start_directory,
            &self.native_origins,
        )
    }

    fn load_native(&self, library: &Path) -> Result<NativeModule, String> {
        native::load(library)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        let folder = PathBuf::from(format!("@{name}"));
        // As in Lute, a script needs its own copy of the batteries. `@internal` is no part of Lute.
        let is_offered = !["batteries", "internal"].contains(&name) || has_library_prefix(from);
        (is_offered && self.is_directory(&folder)).then_some(folder)
    }

    fn module_to_allow(&self, file: &Path) -> Option<String> {
        module_of_lute(file.to_str()?)
    }

    fn read_as_written(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read(&self.as_written(path).ok_or(io::ErrorKind::NotFound)?)
    }

    fn is_file_as_written(&self, path: &Path) -> bool {
        self.as_written(path)
            .is_some_and(|path| self.real_path(&path).is_some() && !self.is_link(&path))
    }

    fn module_for_input(&self) -> Option<&'static str> {
        Some("@lute/io")
    }

    fn read_input(&self) -> io::Result<Vec<u8>> {
        stdio::read_source()
    }

    fn library_with_types(&self) -> &'static [(&'static str, &'static str)] {
        &LIBRARY_WITH_TYPES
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

/// The names of the modules that a script needs a permission for. Others of the library, such as `@std`, need none,
/// because they reach the system only through these.
pub fn modules_of_lute() -> Vec<String> {
    let files = LIBRARY.iter();
    files.filter_map(|(file, _)| module_of_lute(file)).collect()
}

fn module_of_lute(file: &str) -> Option<String> {
    let name = file.strip_suffix(".luau")?;
    let name = name.strip_suffix("/init").unwrap_or(name);
    name.starts_with("@lute/").then(|| name.to_owned())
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

fn has_library_prefix(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"@")
}

fn library_file(path: &Path) -> Option<(&'static str, &'static str)> {
    let index = LIBRARY.binary_search_by_key(&path, |(file, _)| Path::new(file));
    Some(LIBRARY[index.ok()?])
}
