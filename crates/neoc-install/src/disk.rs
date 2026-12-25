//! Files and folders as neoc needs them: never through a link, which could lead out of the project.
//!
//! Limit: whoever can write to the project while neoc runs is trusted, and the decision on packages tells users so. neoc looks first
//! and acts then, by the same path. Who replaces a file or folder by a link or a pipe between the two leads neoc to where that leads.
//! This guards against links that are there before, such as those in version control. Who can put one there meanwhile could as well
//! change the scripts that the user runs. Handles of folders would close the gap, but Rust has them only for some systems.

use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

use crate::Error;

/// In bytes, for files of the user and `neoc.lock`.
pub const LARGEST_FILE: usize = 1 << 24;

/// For a file of the user or `neoc.lock`, when it is read or written.
pub fn check_readable(length: usize) -> io::Result<()> {
    if length > LARGEST_FILE {
        return Err(io::Error::other(format!(
            "it has more than {} MB",
            LARGEST_FILE >> 20
        )));
    }
    Ok(())
}

/// Whether there is a file. Anything else with that name is an error, so that neoc reads and changes nothing outside of
/// the project, where a link can lead, and waits for no pipe.
pub fn has_file(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(found) if found.is_file() => Ok(true),
        Ok(_) => Err(io::Error::other(
            "neoc needs a file here, not a link or a folder",
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether there is a file with exactly this content. Reads no more than it takes to know.
pub fn has_content(path: &Path, content: &[u8]) -> io::Result<bool> {
    if !has_file(path)? {
        return Ok(false);
    }
    let mut file = File::open(path)?;
    if file.metadata()?.len() != content.len() as u64 {
        return Ok(false);
    }
    let found = read_up_to(&mut file, content.len())?;
    Ok(found == content)
}

/// Returns one byte more if there are more, however much that is.
pub fn read_up_to(file: &mut File, length: usize) -> io::Result<Vec<u8>> {
    let mut content = Vec::new();
    file.take(length as u64 + 1).read_to_end(&mut content)?;
    Ok(content)
}

/// Empty if there is no such folder.
pub fn subfolders(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut subfolders = Vec::new();
    match folder.symlink_metadata() {
        Ok(found) if found.is_dir() => {}
        Ok(_) => return Err(not_a_folder()),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(subfolders),
        Err(error) => return Err(error),
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            subfolders.push(entry.path());
        }
    }
    Ok(subfolders)
}

fn not_a_folder() -> io::Error {
    io::Error::other("neoc needs a folder of its own here, not a link or a file")
}

/// Makes a folder for packages, unless it is there. Returns whether it did. A link is an error, because neoc changes and
/// removes what is in its folders.
pub fn make_folder(folder: &Path) -> io::Result<bool> {
    match fs::create_dir(folder) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
        Err(_) if folder.symlink_metadata()?.is_dir() => Ok(false),
        Err(_) => Err(not_a_folder()),
    }
}

pub fn in_file(path: &Path, reason: &dyn std::fmt::Display) -> Error {
    format!("{}: {reason}", path.display())
}
