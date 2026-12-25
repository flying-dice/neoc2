//! Files and folders. A path is bytes, as in scripts: on Unix any, elsewhere UTF-8.

pub mod watch;

use std::{
    cell::RefCell,
    fs::{self, File, FileType, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    MAX_TEXT_SIZE,
    error::Error,
    handles::{Handles, new_handle},
    os_text,
};

thread_local! {
    static OPEN_FILES: RefCell<Handles<Rc<File>>> = const { RefCell::new(Handles::new()) };
}

/// Opens a file that is there and gives its handle, for the functions below.
pub fn open_to_read(path: &[u8]) -> Result<usize, Error> {
    open(path, OpenOptions::new().read(true))
}

/// Opens a file to write to it, and gives its handle, for the functions below. `mode` is as in C, with `x` for a
/// file that must not be there yet:
///
/// - `w` empties the file, `x` makes a new one, and `a` writes to its end.
/// - `w` and `a` make the file if there is none.
pub fn open_to_write(path: &[u8], mode: &str) -> Result<usize, Error> {
    let options = write_options_for_mode(mode);
    let options = options.ok_or_else(|| Error::UnknownMode(mode.to_owned()))?;
    open(path, &options)
}

/// As [`open_to_write`], but to read the file too, and each mode has a `+` behind it. With the mode `r+`, the file must
/// be there, and keeps what is in it.
pub fn open_to_read_and_write(path: &[u8], mode: &str) -> Result<usize, Error> {
    if mode == "r+" {
        return open(path, OpenOptions::new().read(true).write(true));
    }
    let options = mode.strip_suffix('+').and_then(write_options_for_mode);
    let mut options = options.ok_or_else(|| Error::UnknownMode(mode.to_owned()))?;
    open(path, options.read(true))
}

fn write_options_for_mode(mode: &str) -> Option<OpenOptions> {
    let mut options = OpenOptions::new();
    match mode {
        "w" => options.write(true).create(true).truncate(true),
        "x" => options.write(true).create_new(true),
        "a" => options.append(true).create(true),
        _ => return None,
    };
    Some(options)
}

fn open(path: &[u8], options: &OpenOptions) -> Result<usize, Error> {
    let path = path_of(path)?;
    let handle = new_handle()?;
    let file = options
        .open(path)
        .map_err(failed("Error opening file", path))?;
    OPEN_FILES.with_borrow_mut(|files| files.keep(handle, Rc::new(file)));
    Ok(handle)
}

/// It stays open while somebody uses it, also if a script closes it.
fn open_file(handle: usize) -> Result<Rc<File>, Error> {
    let file = OPEN_FILES.with_borrow(|files| files.get(handle).cloned());
    file.ok_or(Error::Closed)
}

/// What is in the file from where the last call has stopped to its end. An error if that is more than a script can have
/// in a text, as it is for a device that never ends.
pub fn read(handle: usize) -> Result<Vec<u8>, Error> {
    read_all_within(handle, MAX_TEXT_SIZE)
}

fn read_all_within(handle: usize, size: usize) -> Result<Vec<u8>, Error> {
    let mut contents = Vec::new();
    let file = open_file(handle)?;
    let mut up_to_one_too_many = (&*file).take(size as u64 + 1);
    let read = up_to_one_too_many.read_to_end(&mut contents);
    if read.map_err(Error::Reading)? > size {
        return Err(Error::Reading(io::ErrorKind::FileTooLarge.into()));
    }
    Ok(contents)
}

/// Writes all of it where the last call has stopped, or at the end of a file that was opened with the mode `a` or `a+`.
pub fn write(handle: usize, contents: &[u8]) -> Result<(), Error> {
    let mut file = &*open_file(handle)?;
    // `write_all` does not ask the system about nothing, and so would accept a file that is only open to read.
    if contents.is_empty() {
        return file.write(contents).map(|_| ()).map_err(Error::Writing);
    }
    file.write_all(contents).map_err(Error::Writing)
}

/// Nothing can use the handle afterwards.
pub fn close(handle: usize) -> Result<(), Error> {
    let file = OPEN_FILES.with_borrow_mut(|files| files.remove(handle));
    file.map(drop).ok_or(Error::Closed)
}

/// Removes a file or a link, but no folder. On Windows, a link to a folder counts as one, so that
/// [`remove_directory`] removes it, and leaves what is in the folder.
pub fn remove(path: &[u8]) -> Result<(), Error> {
    let path = path_of(path)?;
    fs::remove_file(path).map_err(failed("Error removing file", path))
}

/// Whether there is something. A link counts as what it leads to. It is an error if the system cannot say, such
/// as inside of a folder that nobody may enter.
pub fn exists(path: &[u8]) -> Result<bool, Error> {
    let path = path_of(path)?;
    path.try_exists()
        .map_err(failed("Error checking existence of", path))
}

/// `file`, `dir`, `fifo`, `socket`, `char`, `block` or `unknown`, for what a link leads to.
pub fn file_type(path: &[u8]) -> Result<String, Error> {
    let path = path_of(path)?;
    let found = fs::metadata(path).map_err(failed("Error getting type of file", path))?;
    Ok(type_label(found.file_type()).to_owned())
}

/// What the system knows of the file or folder that a path leads to.
pub fn metadata(path: &[u8]) -> Result<Metadata, Error> {
    let path = path_of(path)?;
    let found = fs::metadata(path).and_then(|found| {
        Ok((
            type_label(found.file_type()).to_owned(),
            // Exact up to 9 petabytes.
            found.len() as f64,
            found.permissions().readonly(),
            found.created().ok().map(nanoseconds_since_1970),
            nanoseconds_since_1970(found.accessed()?),
            nanoseconds_since_1970(found.modified()?),
        ))
    });
    found.map_err(failed("Error getting metadata of file", path))
}

/// `(type, size, read_only, created, accessed, modified)`: the type as [`file_type`] says it, the size in bytes, and the
/// times in nanoseconds since 1970, or for one before that or after 2262 the closest that there is. `read_only` is what
/// the file system has noted for it, and does not say whether this program may write to it. Not every system says when it
/// was created.
pub type Metadata = (String, f64, bool, Option<i64>, i64, i64);

/// As far as an `i64` reaches, but not below 0, because no duration in Lute is.
fn nanoseconds_since_1970(time: SystemTime) -> i64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
}

/// Makes a folder in one that is there.
pub fn create_directory(path: &[u8]) -> Result<(), Error> {
    let path = path_of(path)?;
    fs::create_dir(path).map_err(failed("Error creating directory", path))
}

/// Removes an empty folder.
pub fn remove_directory(path: &[u8]) -> Result<(), Error> {
    let path = path_of(path)?;
    fs::remove_dir(path).map_err(failed("Error removing directory", path))
}

/// What is in the folder, in the order of the names: each name, and behind it what [`file_type`] says, but `link`
/// for a link. It is one flat list, because `luau-vm` gives scripts no list of pairs.
pub fn list_directory(path: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    let path = path_of(path)?;
    let entries = fs::read_dir(path).and_then(|entries| {
        entries
            .map(|entry| {
                let entry = entry?;
                Ok((entry.file_name(), entry.file_type()?))
            })
            .collect::<io::Result<Vec<_>>>()
    });
    let mut entries = entries.map_err(failed("Error listing directory", path))?;
    entries.sort_by(|(one, _), (other, _)| one.cmp(other));
    let mut names_and_types = Vec::with_capacity(2 * entries.len());
    for (name, kind) in entries {
        names_and_types.push(os_text::into_bytes(name)?);
        names_and_types.push(type_label(kind).into());
    }
    Ok(names_and_types)
}

/// Makes `link` a second name of the file `source`.
pub fn link(source: &[u8], link: &[u8]) -> Result<(), Error> {
    let (source, link) = (path_of(source)?, path_of(link)?);
    fs::hard_link(source, link).map_err(failed_between(
        "Error creating link to",
        source,
        "at",
        link,
    ))
}

/// Makes a symbolic link that leads to `target`, seen from the folder of `link`.
pub fn symlink(target: &[u8], link: &[u8]) -> Result<(), Error> {
    let (target, link) = (path_of(target)?, path_of(link)?);
    make_symlink(target, link).map_err(failed_between(
        "Error creating symlink to",
        target,
        "at",
        link,
    ))
}

#[cfg(unix)]
fn make_symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(any(unix, windows)))]
fn make_symlink(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Windows has two kinds, so what is there decides.
#[cfg(windows)]
fn make_symlink(target: &Path, link: &Path) -> io::Result<()> {
    let seen_from_link = link.parent().unwrap_or(link).join(target);
    if seen_from_link.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

/// Copies the content of a file and its permissions, as [`std::fs::copy`] does, and as Lute does: into the target if that
/// is there. The source must be a regular file. The target can be another thing that takes bytes, such as a pipe.
///
/// As in Lute, and unlike with `std::fs::copy`, a file that is copied onto itself stays whole, whatever names it has.
pub fn copy(source: &[u8], target: &[u8]) -> Result<(), Error> {
    let (source, target) = (path_of(source)?, path_of(target)?);
    copy_file(source, target).map_err(failed_between("Error copying file", source, "to", target))
}

fn copy_file(source: &Path, target: &Path) -> io::Result<()> {
    // Before anything is opened, because opening a pipe waits for whoever writes to it.
    if !fs::metadata(source)?.is_file() {
        let problem = "the source is not a regular file";
        return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
    }
    if !is_same_file(source, target) {
        fs::copy(source, target)?;
    }
    Ok(())
}

/// Without opening what is there, which could wait.
#[cfg(unix)]
fn is_same_file(path: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    let place = |path| fs::metadata(path).map(|found| (found.dev(), found.ino()));
    matches!((place(path), place(other)), (Ok(one), Ok(two)) if one == two)
}

#[cfg(not(unix))]
fn is_same_file(path: &Path, other: &Path) -> bool {
    same_file::is_same_file(path, other).unwrap_or_default()
}

fn failed(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> Error {
    move |error| Error::Path {
        action,
        path: path.to_owned(),
        error,
    }
}

fn failed_between(
    action: &'static str,
    path: &Path,
    relation: &'static str,
    other: &Path,
) -> impl FnOnce(io::Error) -> Error {
    move |error| Error::Paths {
        action,
        path: path.to_owned(),
        relation,
        other: other.to_owned(),
        error,
    }
}

pub(crate) fn path_of(bytes: &[u8]) -> Result<&Path, Error> {
    os_text::from_bytes(bytes).map(Path::new)
}

fn type_label(kind: FileType) -> &'static str {
    if kind.is_file() {
        "file"
    } else if kind.is_dir() {
        "dir"
    } else if kind.is_symlink() {
        "link"
    } else {
        special_type_label(kind)
    }
}

#[cfg(unix)]
fn special_type_label(kind: FileType) -> &'static str {
    use std::os::unix::fs::FileTypeExt;

    if kind.is_fifo() {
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

#[cfg(not(unix))]
fn special_type_label(_: FileType) -> &'static str {
    "unknown"
}

#[cfg(test)]
mod tests;
