use std::{
    fmt, io,
    path::{Path, PathBuf},
};

/// Why something about the system or the running program is not known.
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

/// Refuses any other path, because one with other characters in it could lead to another file.
pub(crate) fn utf8_path(path: &Path) -> Result<String, Error> {
    let text = path.to_str().ok_or_else(|| Error::NotUtf8(path.into()))?;
    Ok(text.to_owned())
}
