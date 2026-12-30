use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use tempfile::TempDir;

use crate::{
    Error,
    disk::{
        LARGEST_FILE, check_size, has_content, has_file, in_file, make_folder, read_up_to,
        subfolders,
    },
    layout::{DEPTH, PACKAGES, RECORD, folder_from_project, library_in, record_of, starts_in},
    lock::Package,
    manifest,
};

/// In [`PACKAGES`]. Whoever has locked it can change the project. It is never removed, because another program could be
/// waiting for it.
const ACCESS_LOCK: &str = ".lock";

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

    /// How the current directory is called from the folder of the project, which is around it. With `/` on every system.
    pub fn current_folder(&self) -> Result<String, Error> {
        let current =
            env::current_dir().map_err(|error| format!("the current directory: {error}"))?;
        let inside = current.strip_prefix(&self.folder).unwrap_or(Path::new(""));
        let parts: Option<Vec<_>> = inside.iter().map(|part| part.to_str()).collect();
        let parts = parts.ok_or("the current directory has a name that is not in UTF-8")?;
        Ok(parts.join("/"))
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
    ///
    /// Limit: whoever can write to the project meanwhile is trusted, as [`disk`](crate::disk) says. One of them can put a link or a
    /// pipe there right after neoc has looked.
    pub fn read(&self, name: &str) -> Result<Option<String>, Error> {
        let path = self.path(name);
        let read = || {
            if !has_file(&path)? {
                return Ok(None);
            }
            let text = read_up_to(&mut File::open(&path)?, LARGEST_FILE)?;
            check_size(text.len())?;
            let text = String::from_utf8(text);
            text.map(Some).map_err(io::Error::other)
        };
        read().map_err(|error| in_file(&path, &error))
    }

    /// Whether the record of what was installed there is about exactly this package, for this system, and the folder that its alias
    /// leads to and its native module, with the manifest that says what that needs, are there. The other files are not looked at. A folder only gets its name once everything is in it.
    pub fn is_installed(&self, package: &Package) -> bool {
        let around = folder_from_project(package);
        let start = starts_in(&around, package);
        let folders: Vec<_> = start.ancestors().collect();
        let is_folder = |folder: &Path| {
            let found = self.folder.join(folder).symlink_metadata();
            found.is_ok_and(|found| found.is_dir())
        };
        let record = self.folder.join(around.join(RECORD));
        let library = self.folder.join(library_in(&around, &package.source));
        let manifest = library.with_file_name(manifest::FILE);
        let has_native_files = || {
            [library, manifest]
                .iter()
                .all(|file| has_file(file).unwrap_or(false))
        };
        // From the project on, so that nothing is asked about what a link leads to.
        folders.into_iter().rev().all(is_folder)
            && has_content(&record, record_of(package).as_bytes()).unwrap_or(false)
            && (package.native.is_empty() || has_native_files())
    }

    /// The packages that are there, whether the project needs them or not. Links in the folders are left
    /// out: what they lead to is not of neoc. `Err` if the folder of all packages is a link itself.
    ///
    /// Limit: whoever can write to the project meanwhile is trusted, as [`disk`](crate::disk) says. What one of them replaces
    /// by a link after this leads to whatever that leads to.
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

    /// Waits until no other `neoc install` changes this project, and keeps others from it until the result is dropped. On a drive
    /// without locks it keeps nobody away, and returns at once.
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
    ///
    /// Limit: on Windows, what is made in it has the permissions of the project's folder, and keeps them in its place. So whoever can read
    /// the project can read a file with aliases that neoc has changed, also if only the user could before. Rust's library cannot
    /// set access lists there. The decision on packages tells users so.
    pub fn temporary_folder(&self) -> Result<TempDir, Error> {
        let mut builder = tempfile::Builder::new();
        builder.prefix(".neoc-install-");
        // What is copied here can be private.
        #[cfg(unix)]
        builder.permissions(PermissionsExt::from_mode(0o700));
        let folder = builder.tempdir_in(&self.folder);
        folder.map_err(|error| in_file(&self.folder, &error))
    }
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
        match other.try_lock() {
            // On a drive without locks, nobody is kept away.
            Err(TryLockError::Error(error)) if error.kind() == ErrorKind::Unsupported => return,
            result => assert!(matches!(result, Err(TryLockError::WouldBlock))),
        }
        drop(access);
        other.try_lock().unwrap();
    }
}
