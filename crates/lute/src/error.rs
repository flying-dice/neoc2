use std::{
    fmt, io,
    path::{Path, PathBuf},
};

/// Why a function of this crate failed: the system refused it, or a script passed what it cannot use.
#[derive(Debug)]
pub enum Error {
    Closed,
    CurrentDirectory(io::Error),
    ExecutablePath(io::Error),
    HandlesExhausted,
    NoHomeDirectory,
    NotUtf8(PathBuf),
    /// What failed, at which path, and why.
    Path {
        action: &'static str,
        path: PathBuf,
        error: io::Error,
    },
    /// The same between two paths, with the word that is between them in a sentence.
    Paths {
        action: &'static str,
        path: PathBuf,
        relation: &'static str,
        other: PathBuf,
        error: io::Error,
    },
    Reading(io::Error),
    UnknownMode(String),
    Writing(io::Error),
}

impl Error {
    /// A script gets the code of the error from it.
    pub fn kind(&self) -> io::ErrorKind {
        match self {
            Self::CurrentDirectory(error)
            | Self::ExecutablePath(error)
            | Self::Path { error, .. }
            | Self::Paths { error, .. }
            | Self::Reading(error)
            | Self::Writing(error) => error.kind(),
            Self::HandlesExhausted => io::ErrorKind::QuotaExceeded,
            Self::NoHomeDirectory => io::ErrorKind::NotFound,
            Self::NotUtf8(_) => io::ErrorKind::InvalidFilename,
            Self::Closed | Self::UnknownMode(_) => io::ErrorKind::InvalidInput,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("File handle is closed"),
            Self::CurrentDirectory(error) => {
                write!(f, "failed to get current working directory: {error}")
            }
            Self::ExecutablePath(error) => write!(f, "failed to get executable path: {error}"),
            Self::HandlesExhausted => f.write_str(
                "This thread has no number left for another file, even after closing some",
            ),
            Self::NoHomeDirectory => f.write_str("failed to get home directory"),
            Self::NotUtf8(path) => write!(f, "not UTF-8: {}", path.display()),
            Self::Path {
                action,
                path,
                error,
            } => write!(f, "{action} {}: {error}", path.display()),
            Self::Paths {
                action,
                path,
                relation,
                other,
                error,
            } => write!(
                f,
                "{action} {} {relation} {}: {error}",
                path.display(),
                other.display()
            ),
            Self::Reading(error) => write!(f, "Error reading file: {error}"),
            Self::UnknownMode(mode) => write!(f, "Error decoding mode: {mode}"),
            Self::Writing(error) => write!(f, "Error writing file: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// Refuses any other path, because one with other characters in it could lead to another file.
pub(crate) fn utf8_path(path: &Path) -> Result<String, Error> {
    let text = path.to_str().ok_or_else(|| Error::NotUtf8(path.into()))?;
    Ok(text.to_owned())
}
