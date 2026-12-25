//! Reads and changes a small JSON file as a whole. A change is made in the file itself, so that it keeps who may use it, and
//! the system locks it for that long, so that no other `neoc` sees half of a change or makes one at the same time.

use std::{
    error::Error,
    fmt::Display,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Seek, Write},
    path::Path,
    thread,
    time::Duration,
};

/// In bytes, for reading and writing, so that neoc never writes what it does not read again.
const LARGEST: usize = 1_000_000;

/// The text of a file, or of the one that a link leads to. An empty one counts as `{}`: another `neoc` has just made it,
/// and not locked it yet, or could not write to it.
pub fn read(path: &Path) -> io::Result<String> {
    let mut options = File::options();
    options.read(true);
    set_flags(&mut options, false);
    let file = options.open(path)?;
    check_is_file(&file)?;
    match wait_for_lock(|| file.try_lock_shared()) {
        // Some disks on a network cannot do it. Nothing changes a file there, see `change`.
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {}
        other => other?,
    }
    let text = text_of(&file)?;
    Ok(if text.is_empty() { "{}".into() } else { text })
}

/// The new text comes from the one that the file has now, or from `None` if there is no file or no text. On Unix, a new
/// file gets this mode, without what the process leaves out for all files. Fails where the system cannot lock files,
/// because two changes at once could lose one.
pub fn change(
    path: &Path,
    mode_of_new: u32,
    new_text: impl FnOnce(Option<&str>) -> Result<String, String>,
) -> Result<(), String> {
    let change = || {
        // If this fails for a new file, that stays, because another `neoc` can have opened it already.
        change_text(&open_to_change(path, mode_of_new)?, new_text)
    };
    change().map_err(|problem| error_at(path, problem))
}

fn change_text(
    file: &File,
    new_text: impl FnOnce(Option<&str>) -> Result<String, String>,
) -> Result<(), Box<dyn Error>> {
    check_is_file(file)?;
    wait_for_lock(|| file.try_lock())?;
    let old = text_of(file)?;
    let new = new_text((!old.is_empty()).then_some(&old))?;
    if new.len() > LARGEST {
        return Err(too_large().into());
    }
    if new != old {
        overwrite(file, &new).inspect_err(|_| {
            // Such as when the disk is full. There is still room for what was there.
            let _ = overwrite(file, &old);
        })?;
    }
    Ok(())
}

fn overwrite(mut file: &File, text: &str) -> io::Result<()> {
    file.rewind()?;
    file.write_all(text.as_bytes())?;
    file.set_len(text.len() as u64)?;
    file.sync_all()
}

fn open_to_change(path: &Path, mode_of_new: u32) -> io::Result<File> {
    if fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
        return Err(io::Error::other(
            "neoc does not write to where a link leads",
        ));
    }
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    set_flags(&mut options, true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode_of_new);
    #[cfg(not(unix))]
    let _ = mode_of_new;
    options.open(path)
}

/// Waits up to a second for another `neoc`.
fn wait_for_lock(try_lock: impl Fn() -> Result<(), TryLockError>) -> io::Result<()> {
    for _ in 0..100 {
        match try_lock() {
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
            Err(TryLockError::Error(error)) => return Err(error),
            Ok(()) => return Ok(()),
        }
    }
    Err(io::Error::other("another program holds it"))
}

/// To open a pipe can take for ever, until somebody opens its other end. `refuses_links` is for one that somebody makes
/// between the look at the path and this.
#[cfg(unix)]
fn set_flags(options: &mut OpenOptions, refuses_links: bool) {
    use std::os::unix::fs::OpenOptionsExt;

    use rustix::fs::OFlags;

    let mut flags = OFlags::NONBLOCK | OFlags::NOCTTY;
    flags.set(OFlags::NOFOLLOW, refuses_links);
    options.custom_flags(flags.bits().cast_signed());
}

/// Windows has no files that make others wait. A link that it opens itself is no file, so [`check_is_file`] refuses it.
#[cfg(windows)]
fn set_flags(options: &mut OpenOptions, refuses_links: bool) {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    if refuses_links {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
}

/// A pipe or a device could have no end.
fn check_is_file(file: &File) -> io::Result<()> {
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("this is no file"));
    }
    Ok(())
}

fn text_of(file: &File) -> io::Result<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_change_gets_lost_when_several_come_at_once() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        thread::scope(|scope| {
            for _ in 0..30 {
                scope.spawn(|| {
                    change(&path, 0o600, |old| Ok(old.unwrap_or("").to_owned() + "x")).unwrap();
                    assert!(read(&path).unwrap().starts_with('x'));
                });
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
        let new = dir.path().join("new.json");
        assert!(change(&new, 0o600, |_| Err("no".into())).is_err());
        assert_eq!(read(&new).unwrap(), "{}");
    }

    #[test]
    fn what_another_one_writes_is_not_read() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        fs::write(&path, "ab").unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.lock().unwrap();
        assert!(read(&path).unwrap_err().to_string().contains("holds it"));
        assert!(change(&path, 0o600, |_| Ok("c".into())).is_err());
        drop(file);
        assert_eq!(read(&path).unwrap(), "ab");
    }

    #[test]
    fn a_shorter_text_leaves_nothing_of_the_longer_one() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        fs::write(&path, "abc").unwrap();
        change(&path, 0o600, |old| Ok(old.unwrap()[1..].to_owned())).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "bc");
    }

    #[cfg(unix)]
    #[test]
    fn a_new_file_gets_the_mode_and_an_old_one_keeps_its_own() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("letters.json");
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        change(&path, 0o600, |_| Ok("a".into())).unwrap();
        assert_eq!(mode(), 0o600);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        change(&path, 0o600, |_| Ok("b".into())).unwrap();
        assert_eq!(mode(), 0o640);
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
