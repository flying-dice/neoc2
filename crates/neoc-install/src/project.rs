use std::{
    env, fs,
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

    /// A new folder in the project, from which files and folders can be moved to their places if the project is on one disk. It
    /// goes away with the result.
    pub fn temporary_folder(&self) -> Result<TempDir, Error> {
        let folder = tempfile::Builder::new()
            .prefix(".neoc-install-")
            .tempdir_in(&self.folder);
        folder.map_err(|error| in_file(&self.folder, &error))
    }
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
        let release = &packages[&wanted.line()].release;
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
    use super::*;

    #[test]
    fn aliases_lead_to_the_folder_of_all_packages() {
        assert_eq!(FROM_PROJECT, format!("./{PACKAGES}/"));
    }
}
