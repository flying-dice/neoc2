use std::{
    convert::Infallible,
    env, fs, io,
    path::{self, Component, Path, PathBuf},
};

use luau_vm::Files;

/// The paths and sources of Lute's library, in the order of the paths.
const LIBRARY: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/library.rs"));

/// The files on the disk, and Lute's library, whose paths start with `@`.
pub struct FilesAndLibrary {
    /// Empty if the system does not say, such as when it was deleted.
    current_directory: PathBuf,
}

impl FilesAndLibrary {
    pub fn new() -> Self {
        Self {
            current_directory: env::current_dir().unwrap_or_default(),
        }
    }

    /// Where the system finds this script, which must exist.
    ///
    /// Links stay in the path, as in Lute, so that a script finds the files next to the link. Only a `..`
    /// after a link leads out of the folder behind it.
    pub fn path_of_script(&self, file: &Path) -> io::Result<PathBuf> {
        // On Windows this leaves no `..`, because that system does not look at links first.
        let Ok(absolute) = path::absolute(file) else {
            // The system does not say, such as when the current directory was deleted. The script can run, but not
            // find its files.
            return Ok(file.to_owned());
        };
        without_parents(&absolute, |folder| {
            if self.ask(&folder, fs::symlink_metadata)?.is_symlink() {
                self.ask(&folder, fs::canonicalize)
            } else {
                Ok(folder)
            }
        })
    }

    /// Asks the system about this path. If it cannot say, asks again by the way from the current directory. It
    /// takes no path that is too long, such as over 4,095 bytes on Linux, but a script can run from inside of such
    /// a folder.
    fn ask<T>(&self, path: &Path, question: impl Fn(PathBuf) -> io::Result<T>) -> io::Result<T> {
        question(path.to_owned()).or_else(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                return Err(error);
            }
            question(self.way_to(path)).map_err(|_| error)
        })
    }

    fn way_to(&self, path: &Path) -> PathBuf {
        let both = self.current_directory.components().zip(path.components());
        let shared = both.take_while(|(ours, its)| ours == its).count();
        if shared == 0 {
            return path.to_owned();
        }
        let up = self.current_directory.components().skip(shared);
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
            Ok(rest) => env::home_dir()?.join(rest),
            Err(_) => name.to_owned(),
        };
        // Unlike the system, Luau and Lute do not look where a link leads before a `..`.
        let path = self.current_directory.join(name);
        let Ok(path) = without_parents(&path, Ok::<_, Infallible>);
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
            // It does not say the full path if that is too long. The one asked for tells the file from others then.
            let real_path = || self.ask(path, fs::canonicalize);
            let is_file = self
                .ask(path, fs::metadata)
                .is_ok_and(|found| found.is_file());
            is_file.then(|| real_path().unwrap_or_else(|_| path.to_owned()))
        }
    }

    fn is_directory(&self, path: &Path) -> bool {
        if has_library_prefix(path) {
            // In this order, what is in a folder comes right after the folder itself.
            let index_after = LIBRARY.partition_point(|(file, _)| Path::new(file) <= path);
            let next = LIBRARY.get(index_after);
            next.is_some_and(|(file, _)| Path::new(file).starts_with(path))
        } else {
            self.ask(path, fs::metadata)
                .is_ok_and(|found| found.is_dir())
        }
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        if has_library_prefix(file) {
            let (_, source) = library_file(file).ok_or(io::ErrorKind::NotFound)?;
            Ok(source.into())
        } else {
            self.ask(file, fs::read)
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

/// The path without any `..`. Each one leads out of what `target` gives for the folder before it. Above a root it
/// stays in it, as for the system and in Lute, so `/../shop` is `/shop`.
fn without_parents<E>(
    path: &Path,
    target: impl Fn(PathBuf) -> Result<PathBuf, E>,
) -> Result<PathBuf, E> {
    let mut result = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            result = target(result)?;
            result.pop();
        } else {
            result.push(part);
        }
    }
    Ok(result)
}

fn has_library_prefix(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().starts_with(b"@")
}

fn library_file(path: &Path) -> Option<(&'static str, &'static str)> {
    let index = LIBRARY.binary_search_by_key(&path, |(file, _)| Path::new(file));
    Some(LIBRARY[index.ok()?])
}
