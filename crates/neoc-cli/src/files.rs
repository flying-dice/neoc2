use std::{
    env, fs, io,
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
            current_directory: env::current_dir().unwrap_or_default(),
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
            // Unlike the system, Luau and Lute do not look where a link leads before a `..`. Above a root, all of them
            // stay in it, so `/../shop` is `/shop`.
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

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        if has_library_prefix(path) {
            // On Windows the path asked for can have a `\` in it.
            library_file(path).map(|(file, _)| file.into())
        } else {
            // The system knows every way to write a path: links, upper and lower case, and drives.
            path.is_file()
                .then(|| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned()))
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
            let (_, source) = library_file(file).ok_or(io::ErrorKind::NotFound)?;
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
        // The system does not say, such as when the current directory was deleted. The script can run, but not find
        // its files.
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
    path
}

fn has_library_prefix(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"@")
}

fn library_file(path: &Path) -> Option<(&'static str, &'static str)> {
    let index = LIBRARY.binary_search_by_key(&path, |(file, _)| Path::new(file));
    Some(LIBRARY[index.ok()?])
}
