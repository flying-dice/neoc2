//! Changes a project completely or not at all.

use std::{
    fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

use tempfile::TempDir;

use crate::{
    Error,
    project::{PACKAGES, Project, in_file, make_folder},
};

/// Changes to a project that are taken back unless all of them succeed.
pub struct Changes {
    project: PathBuf,
    /// Has what is replaced, until the end.
    temporary: Option<TempDir>,
    old: PathBuf,
    undo: Vec<Undo>,
}

enum Undo {
    Remove(PathBuf),
    /// Stays if something is in it, such as what somebody else has put there.
    RemoveEmptyFolder(PathBuf),
    MoveBack {
        from: PathBuf,
        to: PathBuf,
    },
}

impl Changes {
    pub fn new(project: &Project, temporary: TempDir) -> Result<Self, Error> {
        let old = temporary.path().join("old");
        fs::create_dir(&old).map_err(|error| in_file(&old, &error))?;
        Ok(Self {
            project: project.path(""),
            temporary: Some(temporary),
            old,
            undo: Vec::new(),
        })
    }

    /// Moves a file or folder to this place in the project, which can have something there already. A file with the same
    /// content stays.
    pub fn put(&mut self, new: &Path, place: &Path) -> Result<(), Error> {
        let is_ours = place.starts_with(PACKAGES);
        let mut place = self.project.join(place);
        if !is_ours {
            place = self.follow(place)?;
        }
        self.try_put(new, &place)
            .map_err(|error| in_file(&place, &error))
    }

    /// If a file of the user is a link, that stays, and what it leads to changes. One that leads to nothing is replaced.
    fn follow(&self, file: PathBuf) -> Result<PathBuf, Error> {
        if !file.is_symlink() {
            return Ok(file);
        }
        let Ok(target) = fs::canonicalize(&file) else {
            return Ok(file);
        };
        let project = fs::canonicalize(&self.project);
        let project = project.map_err(|error| in_file(&self.project, &error))?;
        if target.starts_with(project) {
            return Ok(target);
        }
        Err(in_file(
            &file,
            &"it leads out of the project, where neoc changes nothing",
        ))
    }

    fn try_put(&mut self, new: &Path, place: &Path) -> io::Result<()> {
        self.make_parents(place)?;
        // The files of the user are here at every moment, also if this program is killed.
        let is_file = |path: &Path| path.symlink_metadata().is_ok_and(|found| found.is_file());
        if is_file(place) && is_file(new) {
            if fs::read(place)? == fs::read(new)? {
                return Ok(());
            }
            let kept = self.old.join(self.undo.len().to_string());
            fs::copy(place, &kept)?;
            fs::set_permissions(new, fs::metadata(place)?.permissions())?;
            fs::rename(new, place)?;
            self.undo.push(Undo::MoveBack {
                from: kept,
                to: place.to_owned(),
            });
            return Ok(());
        }
        if place.symlink_metadata().is_ok() {
            if !place.starts_with(self.project.join(PACKAGES)) && place.is_dir() {
                return Err(io::Error::other("it is a folder, and should be a file"));
            }
            self.take_away(place)?;
        }
        fs::rename(new, place)?;
        self.undo.push(Undo::Remove(place.to_owned()));
        Ok(())
    }

    /// Takes the file or folder at this place in the project away.
    pub fn remove(&mut self, place: &Path) -> io::Result<()> {
        self.take_away(&self.project.join(place))
    }

    /// Takes all of it away in one step: a part of it could be taken for a package.
    fn take_away(&mut self, path: &Path) -> io::Result<()> {
        let kept = self.old.join(self.undo.len().to_string());
        fs::rename(path, &kept)?;
        self.undo.push(Undo::MoveBack {
            from: kept,
            to: path.to_owned(),
        });
        Ok(())
    }

    fn make_parents(&mut self, place: &Path) -> io::Result<()> {
        // What a link of the user leads to has its folder already.
        let folders: Vec<_> = place
            .ancestors()
            .skip(1)
            .take_while(|folder| folder.starts_with(&self.project) && *folder != self.project)
            .collect();
        for folder in folders.into_iter().rev() {
            if make_folder(folder)? {
                self.undo.push(Undo::RemoveEmptyFolder(folder.to_owned()));
            }
        }
        Ok(())
    }

    /// Nothing is taken back from here on.
    pub fn keep(mut self) {
        self.undo.clear();
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        for undo in self.undo.drain(..).rev() {
            let (path, result) = match &undo {
                Undo::Remove(path) if path.is_dir() => (path, fs::remove_dir_all(path)),
                Undo::Remove(path) => (path, fs::remove_file(path)),
                Undo::RemoveEmptyFolder(path) => match fs::remove_dir(path) {
                    Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => (path, Ok(())),
                    result => (path, result),
                },
                Undo::MoveBack { from, to } => (to, fs::rename(from, to)),
            };
            if let Err(error) = result {
                // Not `eprintln`, which panics if nobody can read this. The rest must be taken back too.
                let mut stderr = io::stderr();
                let _ = writeln!(
                    stderr,
                    "cannot put this back as it was: {}",
                    in_file(path, &error)
                );
                if let Some(temporary) = self.temporary.take() {
                    let _ = writeln!(
                        stderr,
                        "what was there is in {}",
                        temporary.keep().display()
                    );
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
        for name in [
            "project",
            "project/neoc_packages",
            "project/neoc_packages/pears",
            "project/figs",
            "plums",
        ] {
            fs::create_dir(path(name)).unwrap();
        }
        for (name, text) in [
            ("project/neoc_packages/pears/a", "old"),
            ("project/file", "old"),
            ("plums/a", "new"),
            ("new", "new"),
            ("newer", "newer"),
        ] {
            fs::write(path(name), text).unwrap();
        }
        let project = Project::in_folder(path("project"));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary).unwrap();
        changes
            .put(&path("plums"), Path::new("neoc_packages/pears"))
            .unwrap();
        changes.put(&path("newer"), Path::new("file")).unwrap();
        assert_eq!(fs::read(path("project/file")).unwrap(), b"newer");
        changes
            .put(&path("new"), Path::new("sub/folder/file"))
            .unwrap();
        assert_eq!(
            fs::read(path("project/neoc_packages/pears/a")).unwrap(),
            b"new"
        );
        changes.remove(Path::new("figs")).unwrap();
        assert!(!path("project/figs").exists());
        assert!(changes.put(&path("missing"), Path::new("file")).is_err());
        drop(changes);
        assert_eq!(
            fs::read(path("project/neoc_packages/pears/a")).unwrap(),
            b"old"
        );
        assert_eq!(fs::read(path("project/file")).unwrap(), b"old");
        assert!(!path("project/sub").exists());
        assert!(path("project/figs").exists());
    }

    #[cfg(unix)]
    #[test]
    fn what_a_link_leads_to_is_left_alone() {
        use std::os::unix::fs::symlink;

        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        for name in ["project", "project/neoc_packages", "mine", "new"] {
            fs::create_dir(path(name)).unwrap();
        }
        fs::write(path("mine/a"), "mine").unwrap();
        fs::write(path("file"), "").unwrap();
        for name in ["neoc_packages/pears", "neoc_packages/.gitignore", ".luaurc"] {
            symlink(path("mine"), path("project").join(name)).unwrap();
        }
        let project = Project::in_folder(path("project"));
        assert_eq!(project.installed(), [""; 0].map(PathBuf::from));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary).unwrap();
        let mut put = |new: &str, place: &str| changes.put(&path(new), Path::new(place));
        // Neither through a link, nor in the place of a folder of the user.
        assert!(put("file", "neoc_packages/pears/a").is_err());
        assert!(
            put("file", ".luaurc")
                .unwrap_err()
                .contains("out of the project")
        );
        // A link in a folder of neoc is replaced itself.
        put("file", "neoc_packages/.gitignore").unwrap();
        put("new", "neoc_packages/pears").unwrap();
        changes.keep();
        assert_eq!(fs::read(path("mine/a")).unwrap(), b"mine");
        assert!(!path("project/neoc_packages/pears").is_symlink());
        assert!(!path("project/neoc_packages/.gitignore").is_symlink());
        assert!(path("project/.luaurc").is_symlink());
    }

    #[test]
    fn what_somebody_else_puts_into_a_new_folder_stays() {
        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("project")).unwrap();
        fs::write(path("new"), "new").unwrap();
        let project = Project::in_folder(path("project"));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary).unwrap();
        changes.put(&path("new"), Path::new("sub/ours")).unwrap();
        fs::write(path("project/sub/theirs"), "").unwrap();
        drop(changes);
        assert!(!path("project/sub/ours").exists());
        assert!(path("project/sub/theirs").exists());
    }
}
