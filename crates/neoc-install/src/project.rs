use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

use tempfile::TempDir;

use crate::{
    Error,
    layout::{DEPTH, PACKAGES, RECORD, folder_from_project, record_of},
    lock::Package,
    manifest,
};

/// In [`PACKAGES`]. Whoever has locked it can change the project. It is never removed, because another program could be
/// waiting for it.
const ACCESS_LOCK: &str = ".lock";

/// In bytes, for files of the user and `neoc.lock`.
const LARGEST_FILE: usize = 1 << 24;

/// A folder with a manifest, or the one to get it.
pub struct Project {
    folder: PathBuf,
}

impl Project {
    /// The project that the current directory is in. Without one, the current directory becomes it.
    pub fn find() -> Result<Self, Error> {
        let current =
            env::current_dir().map_err(|error| format!("the current directory: {error}"))?;
        for folder in current.ancestors() {
            let file = folder.join(manifest::FILE);
            // One that cannot be used is not passed over: the next one would be another project.
            if has_file(&file).map_err(|error| in_file(&file, &error))? {
                return Ok(Self {
                    folder: folder.to_owned(),
                });
            }
        }
        Ok(Self { folder: current })
    }

    #[cfg(test)]
    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Of its folder. Empty if that has none in UTF-8.
    pub fn name(&self) -> &str {
        let name = self.folder.file_name();
        name.and_then(|name| name.to_str()).unwrap_or_default()
    }

    /// `None` if there is no such file. `Err` for one that is far larger than any that neoc needs, because all of it is in
    /// memory.
    pub fn read(&self, name: &str) -> Result<Option<String>, Error> {
        let path = self.path(name);
        let read = || {
            if !has_file(&path)? {
                return Ok(None);
            }
            let mut text = Vec::new();
            let file = File::open(&path)?;
            // One byte more tells a file that is too large.
            file.take(LARGEST_FILE as u64 + 1).read_to_end(&mut text)?;
            check_readable(text.len())?;
            let text = String::from_utf8(text);
            text.map(Some).map_err(io::Error::other)
        };
        read().map_err(|error| in_file(&path, &error))
    }

    /// Whether the record of what was installed there is about exactly this package, for this system. The files are not
    /// looked at. A folder only gets its name once everything is in it.
    pub fn has_matching_record(&self, package: &Package) -> bool {
        let record = folder_from_project(&package.release).join(RECORD);
        let folders: Vec<_> = record.ancestors().skip(1).collect();
        let is_folder = |folder: &Path| {
            let found = self.folder.join(folder).symlink_metadata();
            found.is_ok_and(|found| found.is_dir())
        };
        let record = self.folder.join(&record);
        // From the project on, so that nothing is asked about what a link leads to.
        folders.into_iter().rev().all(is_folder)
            && has_content(&record, record_of(package).as_bytes()).unwrap_or(false)
    }

    /// The packages that are there, whether the project needs them or not. Links in the folders are left
    /// out: what they lead to is not of neoc. `Err` if the folder of all packages is a link itself.
    pub fn installed(&self) -> Result<Vec<PathBuf>, Error> {
        let mut folders = vec![self.path(PACKAGES)];
        for _level in 0..DEPTH {
            let mut next = Vec::new();
            for folder in &folders {
                next.extend(subfolders(folder).map_err(|error| in_file(folder, &error))?);
            }
            folders = next;
        }
        Ok(folders)
    }

    /// Waits until no other `neoc install` changes this project, and keeps others from it until the result is dropped.
    pub fn wait_for_exclusive_access(&self) -> Result<File, Error> {
        let folder = self.path(PACKAGES);
        make_folder(&folder).map_err(|error| in_file(&folder, &error))?;
        let path = folder.join(ACCESS_LOCK);
        let wait = || {
            // Who can put a link here after this can change the project anyway.
            has_file(&path)?;
            let mut options = OpenOptions::new();
            let file = options
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)?;
            match file.lock() {
                // Some network drives have no locks. Cargo goes on without one there too.
                Err(error) if error.kind() != ErrorKind::Unsupported => Err(error),
                _ => Ok(file),
            }
        };
        wait().map_err(|error| in_file(&path, &error))
    }

    /// A new folder in the project, from which files and folders can be moved to their places if the project is on one disk. It
    /// goes away with the result.
    pub fn temporary_folder(&self) -> Result<TempDir, Error> {
        let folder = tempfile::Builder::new()
            .prefix(".neoc-install-")
            .tempdir_in(&self.folder);
        folder.map_err(|error| in_file(&self.folder, &error))
    }
}

/// For a file of the user or `neoc.lock`, when it is read or written.
pub fn check_readable(length: usize) -> io::Result<()> {
    if length > LARGEST_FILE {
        return Err(io::Error::other(format!(
            "it has more than {} MB",
            LARGEST_FILE >> 20
        )));
    }
    Ok(())
}

/// Whether there is a file. Anything else with that name is an error, so that neoc reads and changes nothing outside of
/// the project, where a link can lead, and waits for no pipe.
pub fn has_file(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(found) if found.is_file() => Ok(true),
        Ok(_) => Err(io::Error::other(
            "neoc needs a file here, not a link or a folder",
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether there is a file with exactly this content. Does not read one of another size.
pub fn has_content(path: &Path, content: &[u8]) -> io::Result<bool> {
    Ok(has_file(path)?
        && fs::metadata(path)?.len() == content.len() as u64
        && fs::read(path)? == content)
}

/// Empty if there is no such folder.
fn subfolders(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut subfolders = Vec::new();
    match folder.symlink_metadata() {
        Ok(found) if found.is_dir() => {}
        Ok(_) => return Err(not_a_folder()),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(subfolders),
        Err(error) => return Err(error),
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            subfolders.push(entry.path());
        }
    }
    Ok(subfolders)
}

fn not_a_folder() -> io::Error {
    io::Error::other("neoc needs a folder of its own here, not a link or a file")
}

/// Makes a folder for packages, unless it is there. Returns whether it did. A link is an error, because neoc changes and
/// removes what is in its folders.
pub fn make_folder(folder: &Path) -> io::Result<bool> {
    match fs::create_dir(folder) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
        Err(_) if folder.symlink_metadata()?.is_dir() => Ok(false),
        Err(_) => Err(not_a_folder()),
    }
}

pub fn in_file(path: &Path, reason: &dyn std::fmt::Display) -> Error {
    format!("{}: {reason}", path.display())
}

#[cfg(test)]
mod tests {
    use std::fs::TryLockError;

    use super::*;

    #[test]
    fn only_one_at_a_time_can_change_a_project() {
        let folder = TempDir::new().unwrap();
        let project = Project::in_folder(folder.path().to_owned());
        let access = project.wait_for_exclusive_access().unwrap();
        let other = File::create(project.path(PACKAGES).join(ACCESS_LOCK)).unwrap();
        assert!(matches!(other.try_lock(), Err(TryLockError::WouldBlock)));
        drop(access);
        other.try_lock().unwrap();
    }
}
