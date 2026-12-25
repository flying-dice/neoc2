//! Files and folders. A path is bytes, as in scripts: on Unix any, elsewhere UTF-8.

mod handles;

use std::{
    fs::{self, File, FileType, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use same_file::Handle;

use crate::{error::Error, os_text};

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
    handles::open_and_keep(|| {
        options
            .open(path)
            .map_err(failed("Error opening file", path))
    })
}

/// What a text in a script can have at most, `MAXSSIZE` in Luau.
const MAX_TEXT_SIZE: usize = 1 << 30;

/// What is in the file from where the last call has stopped to its end. An error if that is more than a script can have
/// in a text, as it is for a device that never ends.
pub fn read(handle: usize) -> Result<Vec<u8>, Error> {
    read_all_within(handle, MAX_TEXT_SIZE)
}

fn read_all_within(handle: usize, size: usize) -> Result<Vec<u8>, Error> {
    let mut contents = Vec::new();
    let file = handles::get(handle)?;
    let mut up_to_one_too_many = (&*file).take(size as u64 + 1);
    let read = up_to_one_too_many.read_to_end(&mut contents);
    if read.map_err(Error::Reading)? > size {
        return Err(Error::Reading(io::ErrorKind::FileTooLarge.into()));
    }
    Ok(contents)
}

/// Writes all of it where the last call has stopped, or at the end of a file that was opened with the mode `a` or `a+`.
pub fn write(handle: usize, contents: &[u8]) -> Result<(), Error> {
    let mut file = &*handles::get(handle)?;
    // `write_all` does not ask the system about nothing, and so would accept a file that is only open to read.
    if contents.is_empty() {
        return file.write(contents).map(|_| ()).map_err(Error::Writing);
    }
    file.write_all(contents).map_err(Error::Writing)
}

/// Nothing can use the handle afterwards.
pub fn close(handle: usize) -> Result<(), Error> {
    handles::remove(handle)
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
/// times in nanoseconds since 1970, or for one before 1677 or after 2262 the closest that an `i64` can be. `read_only` is what the file system has noted for it,
/// and does not say whether this program may write to it. Not every system says when it was created.
pub type Metadata = (String, f64, bool, Option<i64>, i64, i64);

/// As far as an `i64` reaches.
fn nanoseconds_since_1970(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => 0_i64
            .checked_sub_unsigned(before.duration().as_nanos().try_into().unwrap_or(u64::MAX))
            .unwrap_or(i64::MIN),
    }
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

/// Copies what is in the file. A new file gets the permissions of the source, without the set-user-ID, set-group-ID and
/// sticky bits and without what the umask takes away. A file that is there keeps its owner, its permissions and its other
/// names, unless it would show others more than the source does: then a new file takes the place of this name. Lute
/// differs: it always writes into the file that is there, and gives it all permissions of the source. A file copied onto
/// itself stays as it is, whatever names it has.
pub fn copy(source: &[u8], target: &[u8]) -> Result<(), Error> {
    let (source, target) = (path_of(source)?, path_of(target)?);
    copy_file(source, target).map_err(failed_between("Error copying file", source, "to", target))
}

/// Not with `fs::copy`, which empties the target before anyone can see that it is the source. As libuv, which Lute has it
/// from, this compares the open files first.
fn copy_file(source: &Path, target: &Path) -> io::Result<()> {
    let mut source = open_copy_source(source)?;
    let about_source = source.metadata()?;
    if !about_source.is_file() {
        let problem = "the source is not a regular file";
        return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
    }
    let source_identity = Handle::from_file(source.try_clone()?)?;
    let mut options = OpenOptions::new();
    options.write(true);
    // From the start, or others could open a new file before it has the permissions of the source.
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(about_source.permissions().mode() & 0o777);
    }
    let (mut target_file, is_new) = match open_or_create(target, &options) {
        Ok(opened) => opened,
        // Nobody needs to write to a file that is copied onto itself.
        Err(_) if leads_to(target, &source_identity) => return Ok(()),
        Err(error) => return Err(error),
    };
    if Handle::from_file(target_file.try_clone()?)? == source_identity {
        return Ok(());
    }
    let about_target = target_file.metadata()?;
    #[cfg(unix)]
    if !is_new && shows_more(&about_target, &about_source) {
        // Not with other permissions, because whoever has the old file open can read it for as long as they like.
        let path = target.canonicalize()?;
        fs::remove_file(&path)?;
        target_file = options.create_new(true).open(path)?;
    }
    // A pipe or a device cannot be emptied.
    if about_target.is_file() {
        target_file.set_len(0)?;
    }
    io::copy(&mut source, &mut target_file)?;
    // Without a mode, whether a file is read only is all that there is to take over.
    #[cfg(not(unix))]
    if is_new {
        target_file.set_permissions(about_source.permissions())?;
    }
    Ok(())
}

/// Whether anyone but the owner may do more with the regular file `target` than with `source`.
#[cfg(unix)]
fn shows_more(target: &fs::Metadata, source: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;

    let of_others = source.mode() & 0o007;
    // Who is in one group need not be in the other.
    let same_group = target.gid() == source.gid();
    let of_group = if same_group {
        source.mode() & 0o070
    } else {
        of_others << 3
    };
    target.is_file() && target.mode() & 0o077 & !(of_group | of_others) != 0
}

/// Also says whether the file is new.
fn open_or_create(path: &Path, options: &OpenOptions) -> io::Result<(File, bool)> {
    match options.clone().create_new(true).open(path) {
        Ok(file) => Ok((file, true)),
        // To create it is only for a link that leads to nothing yet.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let file = options.clone().create(true).truncate(false).open(path)?;
            Ok((file, false))
        }
        Err(error) => Err(error),
    }
}

/// On Unix this does not wait at a pipe until someone writes to it, so that its type can be looked at.
fn open_copy_source(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    options.read(true).open(path)
}

/// Without opening what is there, which could wait.
#[cfg(unix)]
fn leads_to(path: &Path, file: &Handle) -> bool {
    use std::os::unix::fs::MetadataExt;

    fs::metadata(path).is_ok_and(|found| (found.dev(), found.ino()) == (file.dev(), file.ino()))
}

#[cfg(not(unix))]
fn leads_to(path: &Path, file: &Handle) -> bool {
    Handle::from_path(path).is_ok_and(|found| found == *file)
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

fn path_of(bytes: &[u8]) -> Result<&Path, Error> {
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
