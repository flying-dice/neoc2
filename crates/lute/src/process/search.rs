//! Which file Windows starts for the name of a program, by the rules of Lute, which are those of libuv 1.50. Rust's own differ: it does not look
//! in the folder that the program will run in, and takes a path from the folder that this one runs in.

use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf, is_separator},
};

/// `None` if there is no such file. A name without a folder is looked for in `directory` first if `looks_here_first`, and then in those of `path_variable`,
/// which is `PATH` as the program will see it.
pub fn find(
    program: &OsStr,
    directory: &Path,
    looks_here_first: bool,
    path_variable: &OsStr,
) -> Option<PathBuf> {
    let bytes = program.as_encoded_bytes();
    let is_end_of_folder = |&byte: &u8| is_separator(byte.into()) || byte == b':';
    let name = bytes.rsplit(is_end_of_folder).next().unwrap_or_default();
    if name.is_empty() || program == "." {
        return None;
    }
    // A name with a dot can be the whole one. A dot at its end is no extension.
    let has_extension =
        (name.iter().position(|&byte| byte == b'.')).is_some_and(|place| place + 1 < name.len());
    let dot = OsStr::new(if name.ends_with(b".") { "" } else { "." });
    let with_extension = ["com", "exe"].map(|extension| [program, extension.as_ref()].join(dot));
    let whole = has_extension.then(|| program.to_owned());
    let names: Vec<_> = whole.into_iter().chain(with_extension).collect();
    let file_in = |folder: &Path| {
        let mut files = names.iter().map(|name| folder.join(name));
        files.find(|file| fs::metadata(file).is_ok_and(|found| !found.is_dir()))
    };
    if name.len() < bytes.len() {
        return file_in(directory);
    }
    let here = looks_here_first.then(|| directory.to_owned());
    let folders = env::split_paths(path_variable).filter(|folder| !folder.as_os_str().is_empty());
    here.into_iter()
        .chain(folders.map(|folder| directory.join(folder)))
        .find_map(|folder| file_in(&folder))
}
