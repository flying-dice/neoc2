//! Changes a file as a whole: nobody sees half of a change, and no other `neoc` makes one at the same time.

use std::{
    error::Error,
    fmt::Display,
    fs::{self, File, Permissions},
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
        let old = read(path)?;
        let text = new_text(old.as_ref().map(|(text, _)| text.as_str()))?;
        draft.replace(path, &text, old.map(|(_, permissions)| permissions))?;
        Ok(())
    };
    write().map_err(|problem| error_at(path, problem))
}

/// The text and who may use it, or `None` if there is no file. Fails for a file that must stay as it is.
fn read(path: &Path) -> io::Result<Option<(String, Permissions)>> {
    if fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
        return Err(io::Error::other(
            "neoc does not write to where a link leads",
        ));
    }
    // Opened for writing too, which fails for one that is only for reading.
    let mut file = match File::options().read(true).write(true).open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(Some((text, file.metadata()?.permissions())))
}

pub fn error_at(path: &Path, problem: impl Display) -> String {
    format!("{}: {problem}", path.display())
}

/// The next text of the file, next to it. While it is there, no other `neoc` changes the file.
struct Draft {
    path: PathBuf,
    file: File,
    /// From then on, a file with its path belongs to another `neoc`.
    is_moved: bool,
}

impl Draft {
    /// Waits up to a second for another `neoc`.
    fn new(of: &Path) -> Result<Self, String> {
        let mut path = of.as_os_str().to_owned();
        path.push(".new");
        let path = PathBuf::from(path);
        let mut tries = 0;
        loop {
            match create_new(&path, of) {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file,
                        is_moved: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    tries += 1;
                    if tries > 100 {
                        let problem = "another neoc is writing it. If none is, delete this file";
                        return Err(error_at(&path, problem));
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error_at(&path, error)),
            }
        }
    }

    fn replace(
        mut self,
        path: &Path,
        text: &str,
        permissions: Option<Permissions>,
    ) -> io::Result<()> {
        if let Some(permissions) = permissions {
            self.file.set_permissions(permissions)?;
        }
        self.file.write_all(text.as_bytes())?;
        self.file.sync_all()?;
        fs::rename(&self.path, path)?;
        self.is_moved = true;
        Ok(())
    }
}

/// Whoever may not read the old file must not get to open the new one either, not even before it has any text.
#[cfg(unix)]
fn create_new(path: &Path, old: &Path) -> io::Result<File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let mode = fs::metadata(old).map_or(0o666, |found| found.permissions().mode());
    let mut options = File::options();
    options.write(true).create_new(true).mode(mode & 0o666);
    options.open(path)
}

/// On Windows, a file gets its permissions from the folder.
#[cfg(not(unix))]
fn create_new(path: &Path, _old: &Path) -> io::Result<File> {
    File::create_new(path)
}

impl Drop for Draft {
    fn drop(&mut self) {
        if !self.is_moved {
            let _ = fs::remove_file(&self.path);
        }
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
            for _ in 0..30 {
                scope.spawn(|| change(&path, |old| Ok(old.unwrap_or("").to_owned() + "x")));
            }
        });
        assert_eq!(fs::read_to_string(&path).unwrap(), "x".repeat(30));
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
    fn a_private_file_is_private_from_the_start() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        fs::write(&path, "abc").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o600)).unwrap();
        let mode = |file: &File| file.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&Draft::new(&path).unwrap().file), 0o600);
        change(&path, |_| Ok(String::new())).unwrap();
        assert_eq!(mode(&File::open(&path).unwrap()), 0o600);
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
