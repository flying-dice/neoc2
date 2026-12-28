//! What libuv 1.50.0 asks Windows for, which is what Lute has from it.

use std::{
    fs::{self, File, FileType, Metadata, OpenOptions},
    io,
    os::windows::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, symlink_dir, symlink_file},
    path::{self, Path},
    time::{SystemTime, UNIX_EPOCH},
};

use windows_sys::Win32::{
    Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION},
    Storage::FileSystem::{
        FILE_APPEND_DATA, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_WRITE_DATA,
    },
};

use super::Mode;
use crate::system_error;

/// Of a time in Lute, which has no room for times after 2038 on Windows and wraps around.
pub type Seconds = i32;

pub fn open(path: &Path, mode: Mode) -> io::Result<File> {
    let mut access = match (mode.writes, mode.reads_and_writes) {
        (true, true) => return Err(io::ErrorKind::InvalidInput.into()),
        (false, false) => FILE_GENERIC_READ,
        (true, false) => FILE_GENERIC_WRITE,
        (false, true) => FILE_GENERIC_READ | FILE_GENERIC_WRITE,
    };
    if mode.appends {
        if mode.empties && !mode.is_new {
            // Rust cannot empty a file that it only appends to.
            open(
                path,
                Mode {
                    appends: false,
                    ..mode
                },
            )?;
        }
        access = access & !FILE_WRITE_DATA | FILE_APPEND_DATA;
    }
    let mut options = OpenOptions::new();
    options
        // Rust makes no file without this. What counts is `access_mode`.
        .write(true)
        .access_mode(access)
        .create(mode.creates)
        .create_new(mode.is_new)
        .truncate(mode.empties && !mode.appends)
        // This opens folders too.
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    options.open(path).map_err(system_error::when_opening)
}

/// A link to a folder is a kind of folder for Windows.
pub fn remove(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|about| about.file_type().is_symlink_dir()) {
        return fs::remove_dir(path);
    }
    fs::remove_file(path)
}

/// libuv leaves out a slash at the end, but not that of a drive. So a file with a slash behind it is found, which Windows does not do.
pub fn path_to_look_up(path: &[u8]) -> &[u8] {
    match path {
        [without @ .., b'/' | b'\\'] if without.last().is_some_and(|last| *last != b':') => without,
        _ => path,
    }
}

/// Whether it is `NUL`, by any of its names. Lute can look that up, and Rust cannot.
pub fn is_null_device(path: &Path) -> bool {
    path::absolute(path).is_ok_and(|path| path.as_os_str().eq_ignore_ascii_case(r"\\.\NUL"))
}

/// Finds a link that leads nowhere too.
pub fn find(path: &Path) -> io::Result<()> {
    if is_null_device(path) {
        return Ok(());
    }
    fs::symlink_metadata(path).map(drop)
}

pub fn creation_time(about: &Metadata) -> SystemTime {
    about.created().unwrap_or(UNIX_EPOCH)
}

/// In the order of the system.
pub fn entries(path: &Path) -> io::Result<Vec<(Vec<u8>, &'static str)>> {
    let entries = fs::read_dir(path).map_err(|error| {
        // Windows only says that it finds nothing in it.
        if path.is_file() {
            io::ErrorKind::NotADirectory.into()
        } else {
            error
        }
    })?;
    let entries = entries.map(|entry| {
        let entry = entry?;
        let about = entry.metadata()?;
        // Also what is no link for Rust, such as a file that is only in a cloud.
        let label = if about.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            "link"
        } else {
            type_label(about.file_type())
        };
        Ok((entry.file_name().into_encoded_bytes(), label))
    });
    entries.collect()
}

/// Windows has two kinds. As in Lute, the target decides as it is seen from the current folder, and not from the one of the link.
pub fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    let is_folder = |about: Metadata| about.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0;
    if fs::symlink_metadata(target).is_ok_and(is_folder) {
        symlink_dir(target, link)
    } else {
        symlink_file(target, link)
    }
}

pub fn copy(source: &Path, target: &Path) -> io::Result<()> {
    let Err(error) = fs::copy(source, target) else {
        return Ok(());
    };
    let is_in_use = error.raw_os_error().is_some_and(|code| {
        [ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION].contains(&code.cast_unsigned())
    });
    // By the file itself.
    if is_in_use && same_file::is_same_file(source, target).unwrap_or(false) {
        return Ok(());
    }
    Err(error)
}

pub fn type_label(kind: FileType) -> &'static str {
    if kind.is_file() {
        "file"
    } else if kind.is_dir() {
        "dir"
    } else if kind.is_symlink() {
        "link"
    } else {
        "unknown"
    }
}
