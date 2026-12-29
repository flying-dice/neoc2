//! Reads files as seen from the directory in which neoc has started, whatever a script changes later.

use std::{
    env,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{self, Component, Path, PathBuf},
};

#[cfg(unix)]
use {
    self::unix::Opened,
    rustix::fs::OFlags,
    std::{os::unix::fs::OpenOptionsExt, sync::Arc},
};

/// Luau's largest text.
pub const MAX_SOURCE_SIZE: u64 = 1 << 30;

/// The directory in which neoc has started.
///
/// The system takes no path that is too long, such as over 4,095 bytes on Linux, and none through a folder that the user may not search. But
/// neoc can start inside of such a folder. So where a full path does not work, this goes from the directory that it has kept open. The current
/// directory of the process would not do: scripts can change it at any time, also from another thread.
///
/// On Windows, Rust's library already makes the system take long paths.
#[derive(Clone)]
pub struct StartDirectory {
    /// Empty if the system does not say, such as when it was deleted.
    path: PathBuf,
    /// `None` if the system does not open it.
    #[cfg(unix)]
    opened: Option<Arc<Opened>>,
}

impl StartDirectory {
    /// Where the system finds this script, which must exist. `None` if it does not say, such as when the current
    /// directory was deleted.
    ///
    /// Links stay in the path, as in Lute, so that a script finds the files next to the link. Only a `..` can lead
    /// out of the folder behind a link, to where the path without it does not lead.
    pub fn path_of_script(&self, file: &Path) -> Option<PathBuf> {
        // On Windows this leaves no `..`, because that system does not look at links first.
        let mut result = PathBuf::new();
        for part in path::absolute(file).ok()?.components() {
            if part != Component::ParentDir {
                result.push(part);
                continue;
            }
            let parent_by_name = result.parent().unwrap_or(&result);
            let parent_by_system = result.join(part);
            result = if self.are_one_folder(parent_by_name, &parent_by_system) {
                parent_by_name.to_owned()
            } else {
                self.keep_links(&result, &parent_by_system)?
            };
        }
        Some(result)
    }

    /// The real path of this folder, but with the links of the longest part of `path` that leads to it or around it.
    fn keep_links(&self, path: &Path, folder: &Path) -> Option<PathBuf> {
        let real_path = |path| self.real_path(path).ok();
        let real_folder = real_path(folder)?;
        path.ancestors().find_map(|around| {
            let rest = real_folder.strip_prefix(real_path(around)?).ok()?;
            Some(around.join(rest))
        })
    }

    pub fn locate(&self, name: &Path) -> Option<PathBuf> {
        let name = match name.strip_prefix("~") {
            // On Windows, the part of `~/D:/shop` behind the `~` alone would lead to another drive.
            Ok(rest) if matches!(rest.components().next(), Some(Component::Prefix(_))) => {
                return None;
            }
            Ok(rest) => home_folder()?.join(rest),
            Err(_) => name.to_owned(),
        };
        // Unlike the system, Luau and Lute do not look where a link leads before a `..`.
        let path = without_parents(&self.path().join(name));
        path.is_absolute().then_some(path)
    }
}

/// `None` also for an empty or relative `HOME`, which would lead into the current directory.
fn home_folder() -> Option<PathBuf> {
    env::home_dir().filter(|home| home.is_absolute())
}

/// The path without any `..`, which leads out of the folder before it, also if that is a link. Above a root it stays
/// in it, as for the system and in Lute, so `/../shop` is `/shop`.
fn without_parents(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            result.pop();
        } else {
            result.push(part);
        }
    }
    result
}

/// Every path that these get must be absolute.
impl StartDirectory {
    /// Must come before the first script.
    pub fn of_process() -> Self {
        Self {
            path: env::current_dir().unwrap_or_default(),
            #[cfg(unix)]
            opened: Opened::current().ok().map(Arc::new),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_file(&self, path: &Path) -> bool {
        self.kind(path).is_ok_and(|kind| kind.is_file())
    }

    /// Whether there is a file, or a link to one. An error means that the system does not say, such as for a folder that the user may not
    /// search. [`Self::is_file`] takes that for a no.
    pub fn try_is_file(&self, path: &Path) -> io::Result<bool> {
        match self.kind(path) {
            Ok(kind) => Ok(kind.is_file()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub fn is_directory(&self, path: &Path) -> bool {
        self.kind(path).is_ok_and(|kind| kind.is_dir())
    }

    /// Whether the path itself is a link. On Windows Lute sees what the link leads to, so there it never is.
    #[cfg(not(unix))]
    pub fn is_link(&self, _: &Path) -> bool {
        false
    }

    #[cfg(unix)]
    pub fn is_link(&self, path: &Path) -> bool {
        use rustix::fs::{AtFlags, FileType, lstat};

        let found = lstat(path).map_err(io::Error::from);
        let ask = |opened: &Opened, path: &Path| opened.look_up(path, AtFlags::SYMLINK_NOFOLLOW);
        let found = self.or_from_here(found, path, ask);
        found.is_ok_and(|found| FileType::from_raw_mode(found.st_mode).is_symlink())
    }

    /// Where this is, without links. It is an error if the system does not say, such as for a path that is too long.
    pub fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        let found = fs::canonicalize(path);
        #[cfg(unix)]
        let found = self.or_from_here(found, path, Opened::real_path);
        found
    }

    /// As Lute, this reads as many bytes as the file says that it has. So `/dev/zero` is empty, and a pipe an error.
    pub fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        // Else the system waits until another program opens the pipe.
        #[cfg(unix)]
        options.custom_flags(OFlags::NONBLOCK.bits() as i32);
        let found = options.open(file).and_then(read_known_size);
        #[cfg(unix)]
        let found = self.or_from_here(found, file, Opened::read);
        found
    }

    #[cfg(not(unix))]
    fn kind(&self, path: &Path) -> io::Result<fs::FileType> {
        fs::metadata(path).map(|found| found.file_type())
    }

    #[cfg(unix)]
    fn kind(&self, path: &Path) -> io::Result<rustix::fs::FileType> {
        let found = self.look_up(path)?;
        Ok(rustix::fs::FileType::from_raw_mode(found.st_mode))
    }

    #[cfg(not(unix))]
    pub fn are_one_folder(&self, one: &Path, other: &Path) -> bool {
        one == other
    }

    #[cfg(unix)]
    pub fn are_one_folder(&self, one: &Path, other: &Path) -> bool {
        let identity = |folder| {
            let found = self.look_up(folder).ok()?;
            Some((found.st_dev, found.st_ino))
        };
        identity(one).is_some_and(|one| identity(other) == Some(one))
    }

    #[cfg(unix)]
    fn look_up(&self, path: &Path) -> io::Result<rustix::fs::Stat> {
        let found = rustix::fs::stat(path).map_err(io::Error::from);
        let ask = |opened: &Opened, path: &Path| opened.look_up(path, rustix::fs::AtFlags::empty());
        self.or_from_here(found, path, ask)
    }

    /// Asks again by the way from this directory if the system could not say anything about the path.
    #[cfg(unix)]
    fn or_from_here<T>(
        &self,
        found: io::Result<T>,
        path: &Path,
        ask: impl FnOnce(&Opened, &Path) -> io::Result<T>,
    ) -> io::Result<T> {
        found.or_else(|error| match &self.opened {
            // The other way leads to nothing either.
            Some(opened) if error.kind() != io::ErrorKind::NotFound => {
                ask(opened, &self.way_to(path))
            }
            _ => Err(error),
        })
    }

    #[cfg(unix)]
    fn way_to(&self, path: &Path) -> PathBuf {
        use std::path::Component;

        let both = self.path.components().zip(path.components());
        let shared = both.take_while(|(ours, its)| ours == its).count();
        let up = self.path.components().skip(shared);
        let up = up.map(|_| Component::ParentDir);
        let down = path.components().skip(shared);
        // The dot is for this directory itself.
        [Component::CurDir]
            .into_iter()
            .chain(up)
            .chain(down)
            .collect()
    }
}

fn read_known_size(mut file: File) -> io::Result<Vec<u8>> {
    if file.metadata()?.is_dir() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    let size = file.seek(SeekFrom::End(0))?;
    if size > MAX_SOURCE_SIZE {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    file.rewind()?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size as usize)?;
    file.by_ref().take(size).read_to_end(&mut bytes)?;
    // Another program can make the file shorter in the meantime.
    if bytes.len() as u64 != size {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

#[cfg(unix)]
mod unix {
    use std::{
        io,
        os::fd::OwnedFd,
        path::{Path, PathBuf},
    };

    use super::read_known_size;
    use rustix::fs::{AtFlags, CWD, Mode, OFlags, Stat, openat, statat};

    /// For a folder that is only on the way. The user must be allowed to search it, but not to list it.
    #[cfg(target_os = "linux")]
    const ON_THE_WAY: OFlags = OFlags::PATH.union(OFlags::DIRECTORY);
    /// Apple's `O_SEARCH`, which `rustix` does not have.
    #[cfg(target_vendor = "apple")]
    const ON_THE_WAY: OFlags = OFlags::from_bits_retain(0x4000_0000).union(OFlags::DIRECTORY);
    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    const ON_THE_WAY: OFlags = OFlags::DIRECTORY;

    /// What the system takes at once is 4,096 bytes on Linux and 1,024 on macOS, with a zero at the end. This leaves room for that and for a `/`.
    const LONGEST_PIECE: usize = if cfg!(target_os = "linux") {
        4000
    } else {
        1000
    };

    /// A directory that stays the same one, wherever the process is. The paths go from it, and can have any length.
    pub struct Opened(OwnedFd);

    impl Opened {
        pub fn current() -> io::Result<Self> {
            open(CWD, Path::new("."), ON_THE_WAY).map(Self)
        }

        pub fn look_up(&self, path: &Path, flags: AtFlags) -> io::Result<Stat> {
            self.at_end_of(path, |folder, path| Ok(statat(folder, path, flags)?))
        }

        pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            let file = self.at_end_of(path, |folder, path| {
                open(folder, path, OFlags::RDONLY | OFlags::NONBLOCK)
            })?;
            read_known_size(file.into())
        }

        #[cfg(target_os = "linux")]
        pub fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
            use std::{fs, os::fd::AsRawFd};

            let file = self.at_end_of(path, |folder, path| open(folder, path, OFlags::PATH))?;
            fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
        }

        #[cfg(target_vendor = "apple")]
        pub fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
            use std::{ffi::OsString, os::unix::ffi::OsStringExt};

            // It does not wait for the other end of a pipe.
            let flags = OFlags::RDONLY | OFlags::NONBLOCK;
            let file = self.at_end_of(path, |folder, path| open(folder, path, flags))?;
            let path = rustix::fs::getpath(file)?;
            Ok(OsString::from_vec(path.into_bytes()).into())
        }

        #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
        pub fn real_path(&self, _: &Path) -> io::Result<PathBuf> {
            Err(io::ErrorKind::Unsupported.into())
        }

        /// If the path is too long for the system, opens a folder on the way after each piece that is not.
        fn at_end_of<T>(
            &self,
            path: &Path,
            ask: impl Fn(&OwnedFd, &Path) -> io::Result<T>,
        ) -> io::Result<T> {
            let found = ask(&self.0, path);
            let Err(io::ErrorKind::InvalidFilename) = found.as_ref().map_err(io::Error::kind)
            else {
                return found;
            };
            let mut folder = None;
            let mut piece = PathBuf::new();
            for part in path {
                if piece.as_os_str().len() + part.len() > LONGEST_PIECE {
                    folder = Some(open(
                        folder.as_ref().unwrap_or(&self.0),
                        &piece,
                        ON_THE_WAY,
                    )?);
                    piece.clear();
                }
                piece.push(part);
            }
            ask(folder.as_ref().unwrap_or(&self.0), &piece)
        }
    }

    fn open(folder: impl std::os::fd::AsFd, path: &Path, flags: OFlags) -> io::Result<OwnedFd> {
        Ok(openat(
            folder,
            path,
            flags | OFlags::CLOEXEC,
            Mode::empty(),
        )?)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn only_what_has_a_size_can_fill_the_memory() {
        let here = StartDirectory::of_process();
        assert_eq!(here.read(Path::new("/dev/zero")).unwrap(), b"");
        assert!(here.read(Path::new("/tmp")).is_err());
        // It has no contents, and takes no room.
        let large = tempfile::NamedTempFile::new().unwrap();
        large.as_file().set_len(MAX_SOURCE_SIZE + 1).unwrap();
        assert!(here.read(large.path()).is_err());
        let (pipe, _writer) = io::pipe().unwrap();
        let path = format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&pipe));
        assert!(here.read(Path::new(&path)).is_err());
    }
}
