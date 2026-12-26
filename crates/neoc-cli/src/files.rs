use std::{
    env, fs, io,
    path::{self, Component, Path, PathBuf},
};

#[cfg(target_os = "linux")]
use std::{
    os::fd::{AsRawFd, OwnedFd},
    sync::Arc,
};

use luau_vm::Files;

use crate::sources::Sources;

/// The paths and sources of Lute's library, in the order of the paths.
const LIBRARY: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/library.rs"));

/// The files on the disk, and Lute's library, whose paths start with `@`.
pub struct FilesAndLibrary {
    start: StartDirectory,
    /// Keeps the sources of scripts, so that a question can show the line of one. `None` if neoc cannot ask.
    sources: Option<Sources>,
}

/// The directory in which neoc has started. All names of files go from there, also if a script changes the current directory later.
#[derive(Clone)]
pub struct StartDirectory {
    /// Empty if the system does not say, such as when it was deleted.
    path: PathBuf,
    /// `None` if the system does not open it.
    #[cfg(target_os = "linux")]
    opened: Option<Arc<OwnedFd>>,
}

impl StartDirectory {
    fn get() -> Self {
        Self {
            path: env::current_dir().unwrap_or_default(),
            #[cfg(target_os = "linux")]
            opened: {
                use rustix::fs::{Mode, OFlags, open};

                let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
                open(".", flags, Mode::empty()).ok().map(Arc::new)
            },
        }
    }

    /// Through the open directory, which stays the same one after a change of the current directory. That keeps the path short enough for the system.
    #[cfg(target_os = "linux")]
    fn short_way_to(&self, relative_path: &Path) -> Option<PathBuf> {
        let number = self.opened.as_ref()?.as_raw_fd();
        Some(Path::new(&format!("/proc/self/fd/{number}")).join(relative_path))
    }

    /// `None` if a script has changed the current directory, because the path would lead to something else.
    #[cfg(not(target_os = "linux"))]
    fn short_way_to(&self, relative_path: &Path) -> Option<PathBuf> {
        let is_current = env::current_dir().ok()? == self.path;
        is_current.then(|| relative_path.to_owned())
    }
}

impl FilesAndLibrary {
    pub fn new(sources: Option<Sources>) -> Self {
        Self {
            start: StartDirectory::get(),
            sources,
        }
    }

    /// For a VM from `vm.create`. neoc never asks there, so no question needs the sources.
    pub fn without_sources(start: StartDirectory) -> Self {
        Self {
            start,
            sources: None,
        }
    }

    pub fn start_directory(&self) -> StartDirectory {
        self.start.clone()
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
            result = if self.are_one_folder(parent_by_name, &parent_by_system) {
                parent_by_name.to_owned()
            } else {
                self.keep_links(&result, &parent_by_system)?
            };
        }
        Some(result)
    }

    /// The real path of this folder, but with the links of the longest part of `path` that leads to it or around it.
    fn keep_links(&self, path: &Path, folder: &Path) -> Option<PathBuf> {
        let real_path = |path| self.with_relative_fallback(path, fs::canonicalize).ok();
        let real_folder = real_path(folder)?;
        path.ancestors().find_map(|around| {
            let rest = real_folder.strip_prefix(real_path(around)?).ok()?;
            Some(around.join(rest))
        })
    }

    #[cfg(unix)]
    fn are_one_folder(&self, one: &Path, other: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;

        let identity = |folder| {
            let found = self.with_relative_fallback(folder, fs::metadata).ok()?;
            Some((found.dev(), found.ino()))
        };
        identity(one).is_some_and(|one| identity(other) == Some(one))
    }

    #[cfg(not(unix))]
    fn are_one_folder(&self, one: &Path, other: &Path) -> bool {
        one == other
    }

    /// Asks the system about this path. If it cannot say, asks again by the way from the directory in which neoc started. It
    /// takes no path that is too long, such as over 4,095 bytes on Linux, but a script can run from inside of such
    /// a folder.
    fn with_relative_fallback<T>(
        &self,
        path: &Path,
        operation: impl Fn(PathBuf) -> io::Result<T>,
    ) -> io::Result<T> {
        operation(path.to_owned()).or_else(|error| {
            // The other way leads to nothing either.
            if error.kind() == io::ErrorKind::NotFound {
                return Err(error);
            }
            let way = self.start.short_way_to(&self.relative_path(path));
            way.map_or(Err(error), operation)
        })
    }

    fn relative_path(&self, path: &Path) -> PathBuf {
        let both = self.start.path.components().zip(path.components());
        let shared = both.take_while(|(ours, its)| ours == its).count();
        if shared == 0 {
            return path.to_owned();
        }
        let up = self.start.path.components().skip(shared);
        let up = up.map(|_| Component::ParentDir);
        let down = path.components().skip(shared);
        // The dot is for the current directory itself.
        [Component::CurDir]
            .into_iter()
            .chain(up)
            .chain(down)
            .collect()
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
        let path = without_parents(&self.start.path.join(name));
        path.is_absolute().then_some(path)
    }

    fn name(&self, file: &Path) -> PathBuf {
        let mut name = file
            .strip_prefix(&self.start.path)
            .unwrap_or(file)
            .to_owned();
        // A folder on the disk can have a name like one of the library, or like the home folder.
        if name.starts_with("~") || has_library_prefix(&name) && !has_library_prefix(file) {
            name = Path::new(".").join(name);
        }
        match name.to_str() {
            // Windows takes no `/` in a path that starts like this.
            Some(name) if cfg!(windows) && !name.starts_with(r"\\?\") => {
                name.replace('\\', "/").into()
            }
            _ => name,
        }
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        if has_library_prefix(path) {
            // On Windows the path asked for can have a `\` in it.
            library_file(path).map(|(file, _)| file.into())
        } else {
            // The system knows every way to write a path: links, upper and lower case, and drives.
            let is_file = self
                .with_relative_fallback(path, fs::metadata)
                .is_ok_and(|found| found.is_file());
            // It does not say the full path if that is too long. The one asked for tells the file from others then.
            let real_path = is_file.then(|| self.with_relative_fallback(path, fs::canonicalize))?;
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
            self.with_relative_fallback(path, fs::metadata)
                .is_ok_and(|found| found.is_dir())
        }
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        if has_library_prefix(file) {
            let (_, source) = library_file(file).ok_or(io::ErrorKind::NotFound)?;
            Ok(source.into())
        } else {
            self.with_relative_fallback(file, fs::read)
        }
    }

    fn note_source(&self, name: &Path, source: &[u8]) {
        if let Some(sources) = &self.sources {
            sources.add(name, source);
        }
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        let folder = PathBuf::from(format!("@{name}"));
        // As in Lute, a script needs its own copy of the batteries.
        let is_offered = name != "batteries" || has_library_prefix(from);
        (is_offered && self.is_directory(&folder)).then_some(folder)
    }

    fn module_to_allow(&self, file: &Path) -> Option<String> {
        module_of_lute(file.to_str()?)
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
