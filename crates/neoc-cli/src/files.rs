use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    path::{self, Component, Path, PathBuf},
};

use luau_vm::Files;

/// The paths and sources of Lute's library, in the order of the paths.
const LIBRARY: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/library.rs"));

/// The files on the disk, and Lute's library, whose paths start with `@`.
pub struct FilesAndLibrary {
    /// Empty if it was deleted.
    current_directory: PathBuf,
}

impl FilesAndLibrary {
    pub fn new() -> Self {
        Self {
            current_directory: as_the_disk_spells_it(&env::current_dir().unwrap_or_default()),
        }
    }
}

impl Files for FilesAndLibrary {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        if has_library_prefix(name) {
            return Some(name.to_owned());
        }
        let name = match name.strip_prefix("~") {
            Ok(rest) => env::home_dir()?.join(rest),
            Err(_) => name.to_owned(),
        };
        let mut path = PathBuf::new();
        for part in self.current_directory.join(name).components() {
            // Unlike the system, Luau and Lute do not look where a link leads before a `..`.
            if part == Component::ParentDir {
                path.pop();
            } else {
                path.push(part);
            }
        }
        path.is_absolute().then_some(path)
    }

    fn name(&self, file: &Path) -> PathBuf {
        let mut name = file
            .strip_prefix(&self.current_directory)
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

    fn file(&self, path: &Path) -> Option<PathBuf> {
        if has_library_prefix(path) {
            library_source(path).map(|_| path.to_owned())
        } else {
            path.is_file().then(|| as_the_disk_spells_it(path))
        }
    }

    fn is_directory(&self, path: &Path) -> bool {
        if has_library_prefix(path) {
            let next = LIBRARY.partition_point(|(file, _)| Path::new(file) <= path);
            let next = LIBRARY.get(next);
            next.is_some_and(|(file, _)| Path::new(file).starts_with(path))
        } else {
            path.is_dir()
        }
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        if has_library_prefix(file) {
            let source = library_source(file).ok_or(io::ErrorKind::NotFound)?;
            Ok(source.into())
        } else {
            fs::read(file)
        }
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        match name {
            "lute" | "std" => Some(format!("@{name}").into()),
            // As in Lute, a script needs its own copy of the batteries.
            "batteries" if has_library_prefix(from) => Some("@batteries".into()),
            _ => None,
        }
    }
}

/// Where the system finds this script, which must exist.
///
/// Links stay in the path, as in Lute, so that a script finds the files next to the link. Only a `..`
/// after a link leads out of the folder behind it.
pub fn path_of_script(file: &Path) -> PathBuf {
    // On Windows this leaves no `..`, because that system does not look at links first.
    let Ok(absolute) = path::absolute(file) else {
        // The current directory was deleted. The script can run, but not find its files.
        return file.to_owned();
    };
    let mut path = PathBuf::new();
    for part in absolute.components() {
        if part == Component::ParentDir {
            if path.is_symlink() {
                path = path.canonicalize().unwrap_or(path);
            }
            path.pop();
        } else {
            path.push(part);
        }
    }
    as_the_disk_spells_it(&path)
}

/// The path in the upper and lower case that the disk has it in, so that a file has one path. Links stay in
/// it. On Linux it stays as it is, because its disks rarely have two names for a file.
fn as_the_disk_spells_it(path: &Path) -> PathBuf {
    let Some((folder, name)) = path.parent().zip(path.file_name()) else {
        // A drive or a share. `/` stays as it is.
        return path.as_os_str().to_ascii_uppercase().into();
    };
    let Ok(on_disk) = fs::canonicalize(path) else {
        return path.to_owned();
    };
    if on_disk == path {
        return on_disk;
    }
    let name = if path.is_symlink() {
        name_of_link(folder, name)
    } else {
        on_disk.file_name().unwrap_or(name).to_owned()
    };
    as_the_disk_spells_it(folder).join(name)
}

/// The system only says how the file behind a link is spelled, so this looks for the link in its folder.
fn name_of_link(folder: &Path, name: &OsStr) -> OsString {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let names: Vec<_> = entries.map(|entry| entry.file_name()).collect();
    if names.iter().any(|other| other == name) {
        return name.to_owned();
    }
    let in_lower_case = |name: &OsStr| name.to_string_lossy().to_lowercase();
    let mut names = names.into_iter();
    let alike = names.find(|other| in_lower_case(other) == in_lower_case(name));
    alike.unwrap_or(name.to_owned())
}

fn has_library_prefix(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"@")
}

fn library_source(path: &Path) -> Option<&'static str> {
    let index = LIBRARY.binary_search_by_key(&path, |(file, _)| Path::new(file));
    Some(LIBRARY[index.ok()?].1)
}
