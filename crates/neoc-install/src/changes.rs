//! Changes a project completely or not at all.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use tempfile::TempDir;

use crate::{
    Error,
    project::{Project, in_file},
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
    MoveBack { from: PathBuf, to: PathBuf },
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
        let place = self.project.join(place);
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
        // The files of the user are here at every moment, also if this program is killed.
        if place.is_file() && new.is_file() {
            let kept = self.old.join(self.undo.len().to_string());
            fs::copy(place, &kept)?;
            fs::rename(new, place)?;
            self.undo.push(Undo::MoveBack {
                from: kept,
                to: place.to_owned(),
            });
            return Ok(());
        }
        if place.symlink_metadata().is_ok() {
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

impl Drop for Changes {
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
        for name in ["project", "project/pears", "project/figs", "plums"] {
            fs::create_dir(path(name)).unwrap();
        }
        for (name, text) in [
            ("project/pears/a", "old"),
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
        changes.put(&path("plums"), Path::new("pears")).unwrap();
        changes.put(&path("newer"), Path::new("file")).unwrap();
        assert_eq!(fs::read(path("project/file")).unwrap(), b"newer");
        changes
            .put(&path("new"), Path::new("sub/folder/file"))
            .unwrap();
        assert_eq!(fs::read(path("project/pears/a")).unwrap(), b"new");
        changes.remove(Path::new("figs")).unwrap();
        assert!(!path("project/figs").exists());
        assert!(changes.put(&path("missing"), Path::new("file")).is_err());
        drop(changes);
        assert_eq!(fs::read(path("project/pears/a")).unwrap(), b"old");
        assert_eq!(fs::read(path("project/file")).unwrap(), b"old");
        assert!(!path("project/sub").exists());
        assert!(path("project/figs").exists());
    }
}
