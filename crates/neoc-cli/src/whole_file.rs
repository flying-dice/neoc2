//! Changes a file as a whole: nobody sees half of a change, and no other `neoc` makes one at the same time.

use std::{
    error::Error,
    fmt::Display,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// The new text comes from the one that the file has now, or from `None` if there is no file.
pub fn change(
    path: &Path,
    new_text: impl FnOnce(Option<&str>) -> Result<String, String>,
) -> Result<(), String> {
    let draft = Draft::new(path)?;
    let write = || -> Result<(), Box<dyn Error>> {
        if fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
            return Err("neoc does not write to where a link leads".into());
        }
        // Also open for writing, because a file that is only for reading must stay as it is.
        let text = match File::options().read(true).write(true).open(path) {
            Ok(mut file) => {
                let mut text = String::new();
                file.read_to_string(&mut text)?;
                draft.file.set_permissions(file.metadata()?.permissions())?;
                Some(text)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        (&draft.file).write_all(new_text(text.as_deref())?.as_bytes())?;
        draft.file.sync_all()?;
        Ok(fs::rename(&draft.path, path)?)
    };
    write().map_err(|problem| at(path, problem))
}

pub fn at(path: &Path, problem: impl Display) -> String {
    format!("{}: {problem}", path.display())
}

/// The next text of the file, next to it. While it is there, no other `neoc` changes the file.
struct Draft {
    path: PathBuf,
    file: File,
}

impl Draft {
    /// Waits up to a second for another `neoc`.
    fn new(of: &Path) -> Result<Self, String> {
        let path = of.with_extension("json.new");
        let mut tries = 0;
        loop {
            match File::create_new(&path) {
                Ok(file) => return Ok(Self { path, file }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    tries += 1;
                    if tries > 100 {
                        let problem = "another neoc is writing it. If none is, delete this file";
                        return Err(at(&path, problem));
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(at(&path, error)),
            }
        }
    }
}

impl Drop for Draft {
    /// Nothing is left to remove once it has taken the place of the file.
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_change_gets_lost_when_several_come_at_once() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| change(&path, |old| Ok(old.unwrap_or("").to_owned() + "x")));
            }
        });
        assert_eq!(fs::read_to_string(&path).unwrap(), "xxxxxx");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_mistake_leaves_the_file_as_it_was() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        fs::write(&path, "abc").unwrap();
        assert!(change(&path, |_| Err("no".into())).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "abc");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        std::os::unix::fs::symlink(dir.path().join("elsewhere"), &path).unwrap();
        let error = change(&path, |_| Ok(String::new())).unwrap_err();
        assert!(error.contains("link"), "{error}");
        assert!(!dir.path().join("elsewhere").exists());
    }
}
