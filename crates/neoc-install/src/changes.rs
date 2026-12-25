//! Changes a project completely, or puts everything back as it was. What cannot be put back stays in the temporary folder, and the user is
//! told where that is.
//!
//! Limit: neoc notices what somebody else has changed since it prepared, but not a save in the moment between two system calls
//! that follow each other: between keeping the old file and putting the new one in its place, and between looking at a file and
//! putting the old one back. That save is lost. To move the file away first would close the gap, but leave the project without
//! the file for that moment, and for good if neoc is killed in it. No call that every system has exchanges two files. The decision on
//! packages says so to users.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

use tempfile::{TempDir, TempPath};

use crate::{
    Error,
    disk::{has_content, has_file, in_file, make_folder},
    layout::PACKAGES,
    project::Project,
};

/// Changes to a project that are taken back unless all of them succeed.
pub struct Changes {
    project: PathBuf,
    /// Has what is replaced in `old`, and new packages that are taken back in `undone`, until the end.
    temporary: Option<TempDir>,
    old: PathBuf,
    undone: PathBuf,
    /// What must be in the files of the user, or `None` for a file that must not be there: what was there when the changes were
    /// prepared, and once neoc has changed a file, what it has written. A path that
    /// is no key here is of neoc, and nothing is expected of it.
    expected: BTreeMap<PathBuf, Option<Vec<u8>>>,
    undo: Vec<Undo>,
}

enum Undo {
    RemoveFile {
        path: PathBuf,
        /// What neoc has written there. Somebody can have replaced it since.
        content: Vec<u8>,
    },
    /// Of a package. Everything in it is of neoc, also what somebody has put there since.
    RemoveFolder(PathBuf),
    /// Stays if something is in it, such as what somebody else has put there.
    RemoveEmptyFolder(PathBuf),
    MoveBack {
        from: PathBuf,
        to: PathBuf,
    },
    /// As [`Self::RemoveFile`], for a file in the place of another one.
    MoveFileBack {
        from: PathBuf,
        to: PathBuf,
        content: Vec<u8>,
    },
}

impl Changes {
    /// `expected` has the files of the user by their place in the project, and what was in each when the changes were prepared.
    pub fn new<'a>(
        project: &Project,
        temporary: TempDir,
        expected: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    ) -> Result<Self, Error> {
        let [old, undone] = ["old", "undone"].map(|name| temporary.path().join(name));
        for folder in [&old, &undone] {
            fs::create_dir(folder).map_err(|error| in_file(folder, &error))?;
        }
        let expected = expected.into_iter().map(|(place, text)| {
            let content = text.map(|text| text.as_bytes().to_owned());
            (project.path(place), content)
        });
        Ok(Self {
            project: project.path(""),
            expected: expected.collect(),
            temporary: Some(temporary),
            old,
            undone,
            undo: Vec::new(),
        })
    }

    /// Moves a file or folder to this place in the project. A file with the same content stays. In the folder of neoc,
    /// whatever is there is replaced, and elsewhere only a file.
    pub fn put(&mut self, new: &Path, place: &Path) -> Result<(), Error> {
        let is_ours = place.starts_with(PACKAGES);
        let place = self.project.join(place);
        let mut put = || {
            if !is_ours {
                // An error if there is anything but a file.
                has_file(&place)?;
            }
            self.try_put(new, &place)
        };
        put().map_err(|error| in_file(&place, &error))
    }

    fn try_put(&mut self, new: &Path, place: &Path) -> io::Result<()> {
        self.make_parents(place)?;
        let is_file = |path: &Path| path.symlink_metadata().is_ok_and(|found| found.is_file());
        let content = is_file(new).then(|| fs::read(new)).transpose()?;
        match (self.expected.get(place), &content) {
            // A file of the user that was not there.
            (Some(None), _) => move_to_free_place(new, place)?,
            (_, Some(content)) if is_file(place) => return self.replace_file(new, content, place),
            // One that was there, and is gone.
            (Some(Some(_)), _) => return Err(changed_in_the_meantime()),
            // All of neoc's own.
            (None, _) => {
                if place.symlink_metadata().is_ok() {
                    self.take_away(place)?;
                }
                fs::rename(new, place)?;
            }
        }
        if let Some(content) = &content {
            self.expect(place, content);
        }
        let path = place.to_owned();
        self.undo.push(match content {
            Some(content) => Undo::RemoveFile { path, content },
            None => Undo::RemoveFolder(path),
        });
        Ok(())
    }

    /// In one step, so that the files of the user are there at every moment, also if this program is killed.
    fn replace_file(&mut self, new: &Path, content: &[u8], place: &Path) -> io::Result<()> {
        if has_content(place, content)? {
            self.expect(place, content);
            return Ok(());
        }
        let kept = self.next_backup();
        back_up(place, &kept)?;
        copy_permissions(place, new)?;
        fs::rename(new, place)?;
        self.undo.push(Undo::MoveFileBack {
            from: kept.clone(),
            to: place.to_owned(),
            content: content.to_owned(),
        });
        // Checked now, because nobody finds the old one in its place any more. An error here puts it back.
        match self.expected.get(place) {
            Some(Some(expected)) if !has_content(&kept, expected)? => {
                return Err(changed_in_the_meantime());
            }
            _ => {}
        }
        self.expect(place, content);
        Ok(())
    }

    /// From now on, a file of the user must have this content.
    fn expect(&mut self, place: &Path, content: &[u8]) {
        if let Some(expected) = self.expected.get_mut(place) {
            *expected = Some(content.to_owned());
        }
    }

    /// Takes the file or folder at this place in the project away.
    ///
    /// Limit: whoever can write to the project meanwhile is trusted, as [`disk`](crate::disk) says. Another folder in its
    /// place is taken away too.
    pub fn remove(&mut self, place: &Path) -> io::Result<()> {
        self.take_away(&self.project.join(place))
    }

    /// Takes all of it away in one step: a part of it could be taken for a package.
    fn take_away(&mut self, path: &Path) -> io::Result<()> {
        let kept = self.next_backup();
        fs::rename(path, &kept)?;
        self.undo.push(Undo::MoveBack {
            from: kept,
            to: path.to_owned(),
        });
        Ok(())
    }

    fn next_backup(&self) -> PathBuf {
        self.old.join(self.undo.len().to_string())
    }

    fn make_parents(&mut self, place: &Path) -> io::Result<()> {
        let folders: Vec<_> = place
            .ancestors()
            .skip(1)
            .take_while(|folder| *folder != self.project)
            .collect();
        for folder in folders.into_iter().rev() {
            if make_folder(folder)? {
                self.undo.push(Undo::RemoveEmptyFolder(folder.to_owned()));
            }
        }
        Ok(())
    }

    /// Nothing is taken back from here on. `Err`, and all of it is taken back, if somebody has changed a file of the user since, also
    /// one that stays as it is: what is installed would not fit it.
    pub fn keep(mut self) -> Result<(), Error> {
        for (path, expected) in &self.expected {
            check_expected(path, expected.as_deref()).map_err(|error| in_file(path, &error))?;
        }
        self.undo.clear();
        Ok(())
    }
}

/// `None` for no file.
fn check_expected(path: &Path, expected: Option<&[u8]>) -> io::Result<()> {
    let is_expected = match expected {
        Some(content) => has_content(path, content)?,
        None => !has_file(path)?,
    };
    if is_expected {
        return Ok(());
    }
    Err(changed_in_the_meantime())
}

/// `Err` if something is there, however late it came.
fn move_to_free_place(new: &Path, place: &Path) -> io::Result<()> {
    let moved = TempPath::try_from_path(new)?.persist_noclobber(place);
    moved.map_err(|failed| match failed.error.kind() {
        ErrorKind::AlreadyExists => changed_in_the_meantime(),
        _ => failed.error,
    })
}

fn changed_in_the_meantime() -> io::Error {
    io::Error::other("somebody has changed it in the meantime")
}

/// Keeps a file as another name for it, so that it comes back with its other names. Not every disk can do that. A copy is as
/// good only if the file has no other name.
fn back_up(file: &Path, kept: &Path) -> io::Result<()> {
    fs::hard_link(file, kept).or_else(|error| {
        if error.kind() == ErrorKind::TooManyLinks || has_other_names(file)? {
            return Err(error);
        }
        fs::copy(file, kept)?;
        copy_permissions(file, kept)
    })
}

/// With the owner and the group, which the permissions are about. `Err` if this user cannot give the file to them, and only an
/// administrator can give one to somebody else: then others could read or change it than before.
///
/// Limit: not with access lists, which Rust's library does not know. The decision on packages tells users so.
#[cfg(unix)]
fn copy_permissions(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, chown};

    let wanted = fs::metadata(from)?;
    let found = fs::metadata(to)?;
    if (found.uid(), found.gid()) != (wanted.uid(), wanted.gid()) {
        chown(to, Some(wanted.uid()), Some(wanted.gid())).map_err(|error| {
            io::Error::other(format!(
                "neoc cannot keep its owner and group: {error}. Let its owner run `neoc install`"
            ))
        })?;
    }
    fs::set_permissions(to, wanted.permissions())
}

/// Without access lists on Windows, as [`Project::temporary_folder`] says.
#[cfg(not(unix))]
fn copy_permissions(from: &Path, to: &Path) -> io::Result<()> {
    fs::set_permissions(to, fs::metadata(from)?.permissions())
}

#[cfg(unix)]
fn has_other_names(file: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;

    Ok(fs::metadata(file)?.nlink() > 1)
}

/// Rust cannot ask there yet. If a file there has other names, the disk can give it one more, unless it has too many.
#[cfg(not(unix))]
fn has_other_names(_file: &Path) -> io::Result<bool> {
    Ok(false)
}

/// `Err` if the file is not the one that neoc has put there.
fn check_unchanged(file: &Path, content: &[u8]) -> io::Result<()> {
    if has_content(file, content)? {
        return Ok(());
    }
    Err(io::Error::other("somebody else has changed it since"))
}

/// `Err` if something is in that place, which neoc has not put there or could not remove.
fn move_back(from: &Path, to: &Path) -> io::Result<()> {
    match to.symlink_metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => fs::rename(from, to),
        Err(error) => Err(error),
        Ok(_) => Err(io::Error::other("something else is there now")),
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        for (index, undo) in self.undo.drain(..).enumerate().rev() {
            let (path, result) = match &undo {
                Undo::RemoveFile { path, content } => {
                    let unchanged = check_unchanged(path, content);
                    (path, unchanged.and_then(|()| fs::remove_file(path)))
                }
                // In one step too. It is deleted with the temporary folder. By its path, as everything here: whoever can write to
                // the project meanwhile is trusted, as `disk` says.
                Undo::RemoveFolder(path) => {
                    let removed = self.undone.join(index.to_string());
                    (path, fs::rename(path, removed))
                }
                Undo::RemoveEmptyFolder(path) => match fs::remove_dir(path) {
                    Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => (path, Ok(())),
                    result => (path, result),
                },
                Undo::MoveBack { from, to } => (to, move_back(from, to)),
                Undo::MoveFileBack { from, to, content } => {
                    let unchanged = check_unchanged(to, content);
                    (to, unchanged.and_then(|()| fs::rename(from, to)))
                }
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
            "kiwis",
        ] {
            fs::create_dir(path(name)).unwrap();
        }
        for (name, text) in [
            ("project/neoc_packages/pears/a", "old"),
            ("project/file", "old"),
            ("plums/a", "new"),
            ("kiwis/a", "new"),
            ("new", "new"),
            ("newer", "newer"),
        ] {
            fs::write(path(name), text).unwrap();
        }
        let project = Project::in_folder(path("project"));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary, []).unwrap();
        changes
            .put(&path("plums"), Path::new("neoc_packages/pears"))
            .unwrap();
        changes
            .put(&path("kiwis"), Path::new("neoc_packages/kiwis"))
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
        assert!(!path("project/neoc_packages/kiwis").exists());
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
        assert_eq!(project.installed(), Ok(Vec::new()));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary, []).unwrap();
        let mut put = |new: &str, place: &str| changes.put(&path(new), Path::new(place));
        // Neither through a link, nor in the place of a folder of the user.
        assert!(put("file", "neoc_packages/pears/a").is_err());
        assert!(put("file", ".luaurc").unwrap_err().contains("not a link"));
        // A link in a folder of neoc is replaced itself.
        put("file", "neoc_packages/.gitignore").unwrap();
        put("new", "neoc_packages/pears").unwrap();
        changes.keep().unwrap();
        assert_eq!(fs::read(path("mine/a")).unwrap(), b"mine");
        assert!(!path("project/neoc_packages/pears").is_symlink());
        assert!(!path("project/neoc_packages/.gitignore").is_symlink());
        assert!(path("project/.luaurc").is_symlink());
    }

    #[cfg(unix)]
    #[test]
    fn a_changed_file_keeps_its_owner_group_and_permissions() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};

        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("project")).unwrap();
        for (file, content) in [("project/file", "old"), ("new", "new")] {
            fs::write(path(file), content).unwrap();
        }
        let file = path("project/file");
        // Only an administrator can choose them. For others, this is about the permissions.
        let _ = chown(&file, Some(1), Some(1));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let about = || {
            let found = fs::metadata(&file).unwrap();
            (found.uid(), found.gid(), found.mode())
        };
        let before = about();
        let project = Project::in_folder(path("project"));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary, []).unwrap();
        changes.put(&path("new"), Path::new("file")).unwrap();
        changes.keep().unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(about(), before);
    }

    #[test]
    fn a_file_that_stays_must_be_as_it_was_until_the_end() {
        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("project")).unwrap();
        let project = Project::in_folder(path("project"));
        for changed_by_somebody in [false, true] {
            fs::write(path("project/manifest"), "old").unwrap();
            fs::write(path("project/lock"), "old").unwrap();
            fs::write(path("new"), "new").unwrap();
            let temporary = project.temporary_folder().unwrap();
            let expected = [
                ("manifest", Some("old")),
                ("lock", Some("old")),
                ("settings", None),
            ];
            let mut changes = Changes::new(&project, temporary, expected).unwrap();
            changes.put(&path("new"), Path::new("lock")).unwrap();
            if changed_by_somebody {
                fs::write(path("project/manifest"), "newer").unwrap();
            }
            assert_eq!(changes.keep().is_err(), changed_by_somebody);
            let lock = fs::read_to_string(path("project/lock")).unwrap();
            assert_eq!(lock, if changed_by_somebody { "old" } else { "new" });
        }
    }

    #[test]
    fn what_somebody_else_puts_into_a_new_folder_stays() {
        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("project")).unwrap();
        fs::write(path("new"), "new").unwrap();
        let project = Project::in_folder(path("project"));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary, []).unwrap();
        changes.put(&path("new"), Path::new("sub/ours")).unwrap();
        fs::write(path("project/sub/theirs"), "").unwrap();
        drop(changes);
        assert!(!path("project/sub/ours").exists());
        assert!(path("project/sub/theirs").exists());
    }

    #[test]
    fn what_somebody_else_has_written_since_stays() {
        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("project")).unwrap();
        for file in ["one", "two", "project/one"] {
            fs::write(path(file), file).unwrap();
        }
        let project = Project::in_folder(path("project"));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary, []).unwrap();
        for file in ["one", "two"] {
            changes.put(&path(file), Path::new(file)).unwrap();
            fs::write(path("project").join(file), "theirs").unwrap();
        }
        drop(changes);
        for file in ["project/one", "project/two"] {
            assert_eq!(fs::read(path(file)).unwrap(), b"theirs");
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_somebody_else_has_written_instead_of_a_link_stays() {
        use std::os::unix::fs::symlink;

        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir_all(path("project/neoc_packages")).unwrap();
        fs::write(path("new"), "new").unwrap();
        let place = path("project/neoc_packages/file");
        symlink(path("new"), &place).unwrap();
        let project = Project::in_folder(path("project"));
        let temporary = project.temporary_folder().unwrap();
        let mut changes = Changes::new(&project, temporary, []).unwrap();
        changes
            .put(&path("new"), Path::new("neoc_packages/file"))
            .unwrap();
        fs::write(&place, "theirs").unwrap();
        drop(changes);
        assert!(!place.is_symlink());
        assert_eq!(fs::read(place).unwrap(), b"theirs");
    }

    #[test]
    fn what_somebody_writes_while_neoc_prepares_stays() {
        let folder = TempDir::new().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::create_dir(path("project")).unwrap();
        for file in ["one", "two", "project/one", "project/two"] {
            fs::write(path(file), file).unwrap();
        }
        let project = Project::in_folder(path("project"));
        let temporary = project.temporary_folder().unwrap();
        let expected = [("one", Some("before")), ("two", None)];
        let mut changes = Changes::new(&project, temporary, expected).unwrap();
        for file in ["one", "two"] {
            let error = changes.put(&path(file), Path::new(file)).unwrap_err();
            assert!(error.contains("in the meantime"), "{error}");
        }
        drop(changes);
        for file in ["project/one", "project/two"] {
            assert_eq!(fs::read_to_string(path(file)).unwrap(), file);
        }
    }
}
