//! What libuv 1.50.0 asks Unix for, which is what Lute has from it.

use std::{
    fs::{self, File, FileType, Metadata},
    io::{self, Read},
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use nix::errno::Errno;
use rustix::fs as system;

use super::Mode;

/// Of a time in Lute.
pub type Seconds = i64;

pub fn open(path: &Path, mode: Mode) -> io::Result<File> {
    use system::OFlags;

    let mut flags = OFlags::CLOEXEC;
    // Both together are what Lute asks for too. Linux then gives a file that can neither be read nor written.
    flags.set(OFlags::WRONLY, mode.writes);
    flags.set(OFlags::RDWR, mode.reads_and_writes);
    flags.set(OFlags::APPEND, mode.appends);
    flags.set(OFlags::CREATE, mode.creates);
    flags.set(OFlags::TRUNC, mode.empties);
    flags.set(OFlags::EXCL, mode.is_new);
    let permissions = system::Mode::from_raw_mode(mode.permissions as _);
    open_with(path, flags, permissions)
}

fn open_with(path: &Path, flags: system::OFlags, permissions: system::Mode) -> io::Result<File> {
    let opened = rustix::io::retry_on_intr(|| system::open(path, flags, permissions))?;
    Ok(opened.into())
}

pub fn remove(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

pub fn path_to_look_up(path: &[u8]) -> &[u8] {
    path
}

/// Whether Rust cannot look it up, but Lute can. Here `/dev/null` is a file like any other.
pub fn is_null_device(_: &Path) -> bool {
    false
}

pub fn find(path: &Path) -> io::Result<()> {
    Ok(system::access(path, system::Access::EXISTS)?)
}

/// 1970 if the file system does not say it, and the last change of anything about the file if the system has no way to say it.
pub fn creation_time(about: &Metadata) -> SystemTime {
    about.created().unwrap_or_else(|error| {
        if error.kind() != io::ErrorKind::Unsupported || has_statx() {
            return UNIX_EPOCH;
        }
        let nanoseconds = Duration::from_nanos(about.ctime_nsec().unsigned_abs());
        let seconds = Duration::from_secs(about.ctime().unsigned_abs());
        let second = if about.ctime() < 0 {
            UNIX_EPOCH - seconds
        } else {
            UNIX_EPOCH + seconds
        };
        second + nanoseconds
    })
}

/// Whether the system can say when a file was created, if the file system knows it. Rust has the same error for both.
#[cfg(target_os = "linux")]
fn has_statx() -> bool {
    use std::sync::LazyLock;

    static HAS_STATX: LazyLock<bool> = LazyLock::new(|| {
        let no_flags = system::AtFlags::empty();
        system::statx(system::CWD, "/", no_flags, system::StatxFlags::BTIME).is_ok()
    });
    *HAS_STATX
}

#[cfg(not(target_os = "linux"))]
fn has_statx() -> bool {
    false
}

/// In the order of the bytes of their names.
pub fn entries(path: &Path) -> io::Result<Vec<(Vec<u8>, &'static str)>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name().into_encoded_bytes();
        entries.push((name, type_label(entry.file_type()?)));
    }
    entries.sort();
    Ok(entries)
}

pub fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub fn copy(source: &Path, target: &Path) -> io::Result<()> {
    use system::{Mode, OFlags};

    let source = open_with(source, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())?;
    let about_source = source.metadata()?;
    let mode = Mode::from_raw_mode(about_source.mode() as _);
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::CLOEXEC;
    let opened = open_with(target, flags, mode)?;
    let copied = copy_into(&opened, &source, &about_source, mode)
        .and(close(source))
        .and(close(opened));
    if copied.is_err() {
        // What went wrong before says more than why this does.
        let _ = fs::remove_file(target);
    }
    copied
}

/// Some network drives only say here that they could not keep what was written.
fn close(file: File) -> io::Result<()> {
    match nix::unistd::close(file) {
        // The file is closed all the same.
        Err(Errno::EINTR | Errno::EINPROGRESS) => Ok(()),
        closed => Ok(closed?),
    }
}

fn copy_into(
    target: &File,
    source: &File,
    about_source: &Metadata,
    mode: system::Mode,
) -> io::Result<()> {
    let about_target = target.metadata()?;
    if (about_source.dev(), about_source.ino()) == (about_target.dev(), about_target.ino()) {
        return Ok(());
    }
    match target.set_len(0) {
        // Some network drives refuse this for a new file that is read-only. It is empty anyway.
        Err(error)
            if error.kind() == io::ErrorKind::PermissionDenied && about_target.len() == 0 => {}
        emptied => emptied?,
    }
    let time = |seconds: i64, nanoseconds: i64| system::Timespec {
        tv_sec: seconds as _,
        tv_nsec: nanoseconds as _,
    };
    let times = system::Timestamps {
        last_access: time(about_source.atime(), about_source.atime_nsec()),
        last_modification: time(about_source.mtime(), about_source.mtime_nsec()),
    };
    system::futimens(target, &times)?;
    // Mostly only the administrator can give a file away.
    let _ = std::os::unix::fs::fchown(target, Some(about_source.uid()), Some(about_source.gid()));
    if let Err(error) = system::fchmod(target, mode)
        && !(error == rustix::io::Errno::PERM && is_on_windows_drive(target))
    {
        return Err(error.into());
    }
    // Not more than there was at first. What the system makes while somebody reads it, as in `/proc`, has no size and is not copied.
    let size = io::copy(&mut source.take(about_source.len()), &mut &*target)?;
    // Lute never ends if somebody has made the file shorter meanwhile.
    if size < about_source.len() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

/// Linux lets nobody change permissions there.
#[cfg(target_os = "linux")]
fn is_on_windows_drive(file: &File) -> bool {
    const KINDS: [i64; 3] = [0xFF53_4D42, 0xFE53_4D42, 0x517B];

    #[expect(clippy::unnecessary_cast, reason = "another type on other processors")]
    system::fstatfs(file).is_ok_and(|about| KINDS.contains(&(about.f_type as i64 & 0xFFFF_FFFF)))
}

#[cfg(not(target_os = "linux"))]
fn is_on_windows_drive(_: &File) -> bool {
    false
}

pub fn type_label(kind: FileType) -> &'static str {
    if kind.is_file() {
        "file"
    } else if kind.is_dir() {
        "dir"
    } else if kind.is_symlink() {
        "link"
    } else if kind.is_fifo() {
        "fifo"
    } else if kind.is_socket() {
        "socket"
    } else if kind.is_char_device() {
        "char"
    } else if kind.is_block_device() {
        "block"
    } else {
        "unknown"
    }
}
