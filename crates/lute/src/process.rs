use std::{
    env, fmt, io,
    path::{Path, PathBuf},
};

/// Why something about the running program is not known.
#[derive(Debug)]
pub enum Error {
    CurrentDirectory(io::Error),
    ExecutablePath(io::Error),
    NoHomeDirectory,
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
            Self::NotUtf8(path) => write!(f, "not UTF-8: {}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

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
