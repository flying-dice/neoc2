use std::{
    env,
    ffi::OsString,
    fmt, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// Why something about the running program is not known.
#[derive(Debug)]
pub enum Error {
    CurrentDirectory(io::Error),
    ExecutablePath(io::Error),
    NoHomeDirectory,
    NoArgument(u32),
    NotUtf8(PathBuf),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::CurrentDirectory(error) => {
                write!(f, "failed to get current working directory: {error}")
            }
            Self::ExecutablePath(error) => write!(f, "failed to get executable path: {error}"),
            Self::NoHomeDirectory => f.write_str("failed to get home directory"),
            Self::NoArgument(place) => write!(f, "there is no argument {place}"),
            Self::NotUtf8(path) => write!(f, "not UTF-8: {}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

/// How many arguments the program got, without its own name.
pub fn argument_count() -> u32 {
    arguments().len().try_into().unwrap_or(u32::MAX)
}

/// The argument at this place, of which the first is 0. What is not UTF-8 in it becomes the character `U+FFFD`.
pub fn argument(place: u32) -> Result<String, Error> {
    let argument = usize::try_from(place)
        .ok()
        .and_then(|place| arguments().get(place));
    let argument = argument.ok_or(Error::NoArgument(place))?;
    Ok(argument.to_string_lossy().into_owned())
}

/// Kept, because each call to `args_os` copies all of them.
fn arguments() -> &'static [OsString] {
    static ARGUMENTS: OnceLock<Vec<OsString>> = OnceLock::new();
    ARGUMENTS.get_or_init(|| env::args_os().skip(1).collect())
}

/// [`Error::NotUtf8`] if its path is not UTF-8.
pub fn current_directory() -> Result<String, Error> {
    utf8_path(&env::current_dir().map_err(Error::CurrentDirectory)?)
}

/// [`Error::NotUtf8`] if its path is not UTF-8.
pub fn home_directory() -> Result<String, Error> {
    utf8_path(&env::home_dir().ok_or(Error::NoHomeDirectory)?)
}

/// The file of the running program. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn executable_path() -> Result<String, Error> {
    utf8_path(&env::current_exe().map_err(Error::ExecutablePath)?)
}

/// Refuses any other path, because one with other characters in it could lead to another file.
fn utf8_path(path: &Path) -> Result<String, Error> {
    let text = path.to_str().ok_or_else(|| Error::NotUtf8(path.into()))?;
    Ok(text.to_owned())
}
