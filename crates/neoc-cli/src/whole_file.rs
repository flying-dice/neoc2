//! Reads and changes a file as a whole: nobody sees half of a change, and no other `neoc` makes one at the same time.

use std::{
    error::Error,
    fmt::Display,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// In bytes, for reading and writing, so that neoc never writes what it does not read again.
const LARGEST: usize = 1_000_000;

/// The text of a file, or of the one that a link leads to.
pub fn read(path: &Path) -> io::Result<String> {
    let mut options = File::options();
    never_wait(options.read(true));
    text_of(&options.open(path)?)
}

/// The new text comes from the one that the file has now, or from `None` if there is no file. On Unix, a new file gets
/// this mode.
pub fn change(
    path: &Path,
    mode_of_new: u32,
    new_text: impl FnOnce(Option<&str>) -> Result<String, String>,
) -> Result<(), String> {
    let draft = Draft::new(path)?;
    let write = || -> Result<(), Box<dyn Error>> {
        let old = open_to_change(path)?;
        let old_text = old.as_ref().map(text_of).transpose()?;
        let text = new_text(old_text.as_deref())?;
        if text.len() > LARGEST {
            return Err(too_large().into());
        }
        let old = old.map(|file| file.metadata()).transpose()?;
        draft.replace(path, &text, old, mode_of_new)?;
        Ok(())
    };
    write().map_err(|problem| error_at(path, problem))
}

/// `None` if there is no file. Fails for one that must stay as it is.
fn open_to_change(path: &Path) -> io::Result<Option<File>> {
    if fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
        return Err(io::Error::other(
            "neoc does not write to where a link leads",
        ));
    }
    let mut options = File::options();
    // For writing too, which fails for one that is only for reading.
    never_wait(options.read(true).write(true));
    match options.open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}

/// To open a pipe can take for ever, until somebody opens its other end.
fn never_wait(options: &mut OpenOptions) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        use rustix::fs::OFlags;

        let flags = OFlags::NONBLOCK | OFlags::NOCTTY;
        options.custom_flags(flags.bits().cast_signed());
    }
    #[cfg(not(unix))]
    let _ = options;
}

/// A pipe or a device could have no end.
fn text_of(file: &File) -> io::Result<String> {
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("this is no file"));
    }
    let mut text = String::new();
    file.take(LARGEST as u64 + 1).read_to_string(&mut text)?;
    if text.len() > LARGEST {
        return Err(too_large());
    }
    Ok(text)
}

fn too_large() -> io::Error {
    io::Error::other("this is larger than a megabyte")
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
            match create_new(&path) {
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
        old: Option<Metadata>,
        mode_of_new: u32,
    ) -> io::Result<()> {
        self.file.write_all(text.as_bytes())?;
        match old {
            Some(old) => give_same_access(&self.file, &old)?,
            None => set_mode(&self.file, mode_of_new)?,
        }
        self.file.sync_all()?;
        fs::rename(&self.path, path)?;
        self.is_moved = true;
        Ok(())
    }
}

/// Only for ourselves until it has its text, because the old file can be private.
fn create_new(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.write(true).create_new(true).open(path)
}

#[cfg(unix)]
fn give_same_access(file: &File, old: &Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, fchown};

    // Only an administrator can do this. For others, the file is then theirs, as for most editors.
    let _ = fchown(file, Some(old.uid()), None);
    // The mode would give the same to another group.
    if file.metadata()?.gid() != old.gid() {
        fchown(file, None, Some(old.gid()))?;
    }
    file.set_permissions(old.permissions())
}

#[cfg(unix)]
fn set_mode(file: &File, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    file.set_permissions(fs::Permissions::from_mode(mode))
}

/// On Windows, a file has the access that its folder says.
#[cfg(not(unix))]
fn give_same_access(_: &File, _: &Metadata) -> io::Result<()> {
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_: &File, _: u32) -> io::Result<()> {
    Ok(())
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
                scope.spawn(|| change(&path, 0o600, |old| Ok(old.unwrap_or("").to_owned() + "x")));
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
        assert!(change(&path, 0o600, |_| Err("no".into())).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "abc");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_keeps_who_may_use_it_and_a_draft_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        change(&path, 0o640, |_| {
            assert_eq!(mode(&dir.path().join("letters.json.new")), 0o600);
            Ok(String::new())
        })
        .unwrap();
        assert_eq!(mode(&path), 0o640);
        change(&path, 0o600, |_| Ok(String::new())).unwrap();
        assert_eq!(mode(&path), 0o640);
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_or_a_device_is_an_error_at_once() {
        let dir = tempfile::TempDir::new().unwrap();
        let pipe = dir.path().join("pipe");
        rustix::fs::mkfifoat(rustix::fs::CWD, &pipe, rustix::fs::Mode::RWXU).unwrap();
        for path in [&*pipe, Path::new("/dev/zero")] {
            assert!(read(path).unwrap_err().to_string().contains("no file"));
        }
        assert!(change(&pipe, 0o600, |_| Ok(String::new())).is_err());
    }

    #[test]
    fn nothing_too_large_is_read_or_written() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        change(&path, 0o600, |_| Ok("x".repeat(LARGEST))).unwrap();
        assert_eq!(read(&path).unwrap().len(), LARGEST);
        let error = change(&path, 0o600, |old| Ok(old.unwrap().to_owned() + "x"));
        assert!(error.unwrap_err().contains("larger"));
        fs::write(&path, "x".repeat(LARGEST + 1)).unwrap();
        assert!(read(&path).unwrap_err().to_string().contains("larger"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        std::os::unix::fs::symlink(dir.path().join("elsewhere"), &path).unwrap();
        let error = change(&path, 0o600, |_| Ok(String::new())).unwrap_err();
        assert!(error.contains("link"), "{error}");
        assert!(!dir.path().join("elsewhere").exists());
    }
}
