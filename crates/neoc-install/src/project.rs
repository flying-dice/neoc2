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

    /// A new folder on the same disk, which goes away with the result.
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
    folder.join(release.repository.name())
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
            release.repository.name()
        );
        (name.clone(), path)
    };
    dependencies.iter().map(alias).collect()
}

/// Changes to a project that are taken back unless all of them succeed.
pub struct Changes<'project> {
    project: &'project Project,
    /// Has what is replaced, until the end.
    temporary: Option<TempDir>,
    old: PathBuf,
    undo: Vec<Undo>,
}

enum Undo {
    Remove(PathBuf),
    MoveBack { from: PathBuf, to: PathBuf },
}

impl<'project> Changes<'project> {
    pub fn new(project: &'project Project, temporary: TempDir) -> Result<Self, Error> {
        let old = temporary.path().join("old");
        fs::create_dir(&old).map_err(|error| in_file(&old, &error))?;
        Ok(Self {
            project,
            temporary: Some(temporary),
            old,
            undo: Vec::new(),
        })
    }

    /// Moves a file or folder to this place in the project, which can have something there already. A file with the same
    /// content stays.
    pub fn put(&mut self, new: &Path, place: &Path) -> Result<(), Error> {
        let place = self.project.folder.join(place);
        // A link stays, and what it leads to changes.
        let place = fs::canonicalize(&place).unwrap_or(place);
        let content = fs::read(new).ok();
        if content.is_some() && content == fs::read(&place).ok() {
            return Ok(());
        }
        self.try_put(new, &place)
            .map_err(|error| in_file(&place, &error))
    }

    fn try_put(&mut self, new: &Path, place: &Path) -> io::Result<()> {
        self.make_parents(place)?;
        if place.symlink_metadata().is_ok() {
            let kept = self.old.join(self.undo.len().to_string());
            fs::rename(place, &kept)?;
            self.undo.push(Undo::MoveBack {
                from: kept,
                to: place.to_owned(),
            });
        }
        fs::rename(new, place)?;
        self.undo.push(Undo::Remove(place.to_owned()));
        Ok(())
    }

    fn make_parents(&mut self, place: &Path) -> io::Result<()> {
        let missing: Vec<_> = place
            .ancestors()
            .skip(1)
            .take_while(|folder| !folder.exists())
            .collect();
        for folder in missing.into_iter().rev() {
            fs::create_dir(folder)?;
            self.undo.push(Undo::Remove(folder.to_owned()));
        }
        Ok(())
    }

    /// Nothing is taken back from here on.
    pub fn keep(mut self) {
        self.undo.clear();
    }
}

impl Drop for Changes<'_> {
    fn drop(&mut self) {
        for undo in self.undo.drain(..).rev() {
            let result = match &undo {
                Undo::Remove(path) if path.is_dir() => fs::remove_dir_all(path),
                Undo::Remove(path) => fs::remove_file(path),
                Undo::MoveBack { from, to } => fs::rename(from, to),
            };
            if let (Err(error), Undo::Remove(path) | Undo::MoveBack { to: path, .. }) =
                (result, &undo)
            {
                eprintln!("cannot put this back as it was: {}", in_file(path, &error));
                if let Some(temporary) = self.temporary.take() {
                    eprintln!("what was there is in {}", temporary.keep().display());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_takes_everything_back() {
        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        for name in ["project", "project/pears", "plums"] {
            fs::create_dir(path(name)).unwrap();
        }
        for (name, text) in [
            ("project/pears/a", "old"),
            ("project/file", "old"),
            ("plums/a", "new"),
            ("new", "new"),
        ] {
            fs::write(path(name), text).unwrap();
        }
        let project = Project {
            folder: path("project"),
        };
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary).unwrap();
        changes.put(&path("plums"), Path::new("pears")).unwrap();
        changes
            .put(&path("new"), Path::new("sub/folder/file"))
            .unwrap();
        assert_eq!(fs::read(path("project/pears/a")).unwrap(), b"new");
        assert!(changes.put(&path("missing"), Path::new("file")).is_err());
        drop(changes);
        assert_eq!(fs::read(path("project/pears/a")).unwrap(), b"old");
        assert_eq!(fs::read(path("project/file")).unwrap(), b"old");
        assert!(!path("project/sub").exists());
    }
}
