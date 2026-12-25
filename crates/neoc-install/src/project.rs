use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use neoc_module::files::library;
use tempfile::TempDir;

use crate::{
    Error, aliases::Aliases, lock::Package, lock::Packages, manifest, names::Dependencies,
    release::Release, system,
};

/// Where packages are, next to `neoc.toml`. All of it belongs to neoc.
pub const PACKAGES: &str = "neoc_packages";
/// How the paths to them start, from the project and from the aliases that neoc writes for a package: see [`folder_of`].
pub const FROM_PROJECT: &str = "./neoc_packages/";
pub const FROM_PACKAGE: &str = "../../../";
/// In the folder for a package, says which files are there.
const RECORD: &str = ".installed";
/// In [`PACKAGES`]. Whoever has locked it can change the project. It is never removed, because another program could be
/// waiting for it.
const LOCK: &str = ".lock";

/// A folder with a `neoc.toml`, or the one to get it.
pub struct Project {
    folder: PathBuf,
}

impl Project {
    /// The project that the current directory is in. Without one, the current directory becomes it.
    pub fn find() -> Result<Self, Error> {
        let current =
            env::current_dir().map_err(|error| format!("the current directory: {error}"))?;
        let around = current
            .ancestors()
            .find(|folder| folder.join(manifest::FILE).is_file());
        Ok(Self {
            folder: around.unwrap_or(&current).to_owned(),
        })
    }

    #[cfg(test)]
    pub fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// `None` if there is no such file.
    pub fn read(&self, name: &str) -> Result<Option<String>, Error> {
        let path = self.path(name);
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(in_file(&path, &error)),
        }
    }

    /// Whether exactly this package is there, for this system. A folder only gets its name once everything is in it.
    pub fn has(&self, package: &Package) -> bool {
        let folder = self.folder.join(folder_of(&package.release));
        fs::read_to_string(folder.join(RECORD)).is_ok_and(|found| found == record_of(package))
    }

    /// The packages that are there, whether the project needs them or not.
    pub fn installed(&self) -> Vec<PathBuf> {
        let subfolders = |folder: PathBuf| {
            fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
        };
        let owners = subfolders(self.path(PACKAGES)).flat_map(subfolders);
        owners.flat_map(subfolders).collect()
    }

    /// Waits until no other `neoc install` changes this project, and keeps others from it until the result is dropped.
    pub fn wait_for_exclusive_access(&self) -> Result<File, Error> {
        let folder = self.path(PACKAGES);
        fs::create_dir_all(&folder).map_err(|error| in_file(&folder, &error))?;
        let path = folder.join(LOCK);
        let wait = || {
            let file = File::create(&path)?;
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

/// Equal for paths to one file, also where `/` and `\` or upper and lower case make no difference.
pub fn parts_of(path: &Path) -> Vec<OsString> {
    let parts = path.components();
    parts
        .map(|part| part.as_os_str().to_ascii_lowercase())
        .collect()
}

pub fn in_file(path: &Path, reason: &dyn std::fmt::Display) -> Error {
    format!("{}: {reason}", path.display())
}

/// The path to the folder for a package, from the folder of all packages.
fn path_of(release: &Release) -> String {
    format!("github.com/{release}")
}

/// The folder for a package, from the project. In it are the aliases of the package, in a `.luaurc`, and next to that the
/// folder with its files: Luau looks for the aliases of an `init.luau` only outside of the folder that this is in.
pub fn folder_of(release: &Release) -> PathBuf {
    Path::new(PACKAGES).join(path_of(release))
}

/// The folder with the files, in the folder for the package.
pub fn files_in(folder: &Path, release: &Release) -> PathBuf {
    folder.join(name_of_files(release))
}

fn name_of_files(release: &Release) -> &str {
    release.repository.name()
}

pub fn library_in(folder: &Path, release: &Release) -> PathBuf {
    files_in(folder, release).join(library())
}

/// Says what is in the folder for a package, once everything is.
pub fn write_record(folder: &Path, package: &Package) -> io::Result<()> {
    fs::write(folder.join(RECORD), record_of(package))
}

/// The checksums of the files and of the native module, if there is one for this system.
fn record_of(package: &Package) -> String {
    let native = package.native.get(system::THIS).map_or("", String::as_str);
    format!("{}\n{native}\n", package.checksum)
}

/// The aliases for what a project or a package names. `to_packages` leads from there to the folder of all packages.
pub fn aliases_for(dependencies: &Dependencies, packages: &Packages, to_packages: &str) -> Aliases {
    let alias = |(name, wanted): (&String, &Release)| {
        // The lock file has a package for everything that anyone names.
        let release = &packages[&wanted.release_line()].release;
        let path = format!(
            "{to_packages}{}/{}",
            path_of(release),
            name_of_files(release)
        );
        (name.clone(), path)
    };
    dependencies.iter().map(alias).collect()
}

#[cfg(test)]
mod tests {
    use std::fs::TryLockError;

    use super::*;

    #[test]
    fn aliases_lead_to_the_folder_of_all_packages() {
        assert_eq!(FROM_PROJECT, format!("./{PACKAGES}/"));
    }

    #[test]
    fn a_path_written_in_another_way_has_the_same_parts() {
        let joined: PathBuf = ["a", "Pears@v1.0.0-RC.1"].iter().collect();
        assert_eq!(
            parts_of(Path::new("a/pears@v1.0.0-rc.1")),
            parts_of(&joined)
        );
        assert_ne!(parts_of(Path::new("a/pears@v1.0.0")), parts_of(&joined));
    }

    #[test]
    fn only_one_at_a_time_can_change_a_project() {
        let folder = TempDir::new().unwrap();
        let project = Project::in_folder(folder.path().to_owned());
        let access = project.wait_for_exclusive_access().unwrap();
        let other = File::create(project.path(PACKAGES).join(LOCK)).unwrap();
        assert!(matches!(other.try_lock(), Err(TryLockError::WouldBlock)));
        drop(access);
        other.try_lock().unwrap();
    }
}
