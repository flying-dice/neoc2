use std::{
    fmt, io,
    path::{Path, PathBuf},
};

use crate::system_error::{words, words_when_reading, words_when_writing};

/// Why a function of this crate failed: the system refused it, or a script passed what it cannot use.
#[derive(Debug)]
pub enum Error {
    /// For [`crypto::hash_password`](crate::crypto::hash_password).
    CannotHashPassword,
    /// For [`crypto::open`](crate::crypto::open).
    CannotOpenBox,
    /// For [`crypto::seal`](crate::crypto::seal).
    CannotSealBox,
    Closed,
    CurrentDirectory(io::Error),
    ExecutablePath(io::Error),
    HandlesExhausted,
    HostName(io::Error),
    /// For [`fs::list_directory`](crate::fs::list_directory).
    Listing {
        path: PathBuf,
        error: io::Error,
    },
    NoHomeDirectory,
    NotEnoughMemory,
    NotUtf8(PathBuf),
    /// What failed, at which path, and why.
    Path {
        action: &'static str,
        path: PathBuf,
        error: io::Error,
    },
    /// The same from one path to another.
    Paths {
        action: &'static str,
        path: PathBuf,
        other: PathBuf,
        error: io::Error,
    },
    Random(getrandom::Error),
    Reading(io::Error),
    /// About the computer, such as when it was started.
    SystemInformation(io::Error),
    UnknownHash(String),
    UnknownMode(String),
    Writing(io::Error),
    /// What has another length than so many bytes.
    WrongLength {
        what: &'static str,
        expected: usize,
    },
}

impl Error {
    /// A script gets the code of the error from it.
    pub fn kind(&self) -> io::ErrorKind {
        match self {
            Self::CurrentDirectory(error)
            | Self::ExecutablePath(error)
            | Self::Listing { error, .. }
            | Self::Path { error, .. }
            | Self::Paths { error, .. }
            | Self::Reading(error)
            | Self::HostName(error)
            | Self::SystemInformation(error)
            | Self::Writing(error) => error.kind(),
            Self::CannotOpenBox => io::ErrorKind::InvalidData,
            Self::CannotSealBox | Self::Random(_) => io::ErrorKind::Other,
            Self::HandlesExhausted => io::ErrorKind::QuotaExceeded,
            Self::NoHomeDirectory => io::ErrorKind::NotFound,
            Self::CannotHashPassword | Self::NotEnoughMemory => io::ErrorKind::OutOfMemory,
            Self::NotUtf8(_) => io::ErrorKind::InvalidFilename,
            Self::Closed
            | Self::UnknownHash(_)
            | Self::UnknownMode(_)
            | Self::WrongLength { .. } => io::ErrorKind::InvalidInput,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            // Lute says so whatever the reason is.
            Self::CannotHashPassword => f.write_str("hash: hit memory limit for password hashing"),
            Self::CannotOpenBox => f.write_str("open: failed to verify the message"),
            Self::CannotSealBox => f.write_str("the message is too long"),
            Self::Closed => f.write_str("File handle is closed"),
            Self::CurrentDirectory(error) => {
                write!(
                    f,
                    "failed to get current working directory: {}",
                    words(error)
                )
            }
            Self::ExecutablePath(error) => {
                write!(f, "Failed to get executable path: {}", words(error))
            }
            Self::HandlesExhausted => f.write_str(
                "This program has no number left for another file, even after closing some",
            ),
            Self::Listing { path, error } => write!(
                f,
                "listdir: Error listing directory {} ({})",
                path.display(),
                words(error)
            ),
            Self::NoHomeDirectory => {
                f.write_str("failed to get home directory: no such file or directory")
            }
            Self::NotEnoughMemory => f.write_str("not enough memory"),
            Self::NotUtf8(path) => write!(f, "not UTF-8: {}", path.display()),
            Self::Path {
                action,
                path,
                error,
            } => write!(f, "{action} {}: {}", path.display(), words(error)),
            Self::Paths {
                action,
                path,
                other,
                error,
            } => write!(
                f,
                "{action} from {} to {}: {}",
                path.display(),
                other.display(),
                words(error)
            ),
            Self::Random(error) => write!(f, "the system has no random bytes: {error}"),
            Self::Reading(error) => write!(f, "Error reading file: {}", words_when_reading(error)),
            Self::HostName(error) => write!(f, "failed to get hostname: {}", words(error)),
            Self::SystemInformation(error) => write!(f, "libuv error: {}", words(error)),
            Self::UnknownHash(name) => write!(f, "unknown hash function: {name}"),
            // Lute's text ends with a line break.
            Self::UnknownMode(mode) => writeln!(f, "Error decoding mode: {mode}"),
            Self::Writing(error) => write!(f, "Error writing file: {}", words_when_writing(error)),
            Self::WrongLength { what, expected } => {
                write!(f, "the {what} does not have {expected} bytes")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Refuses any other path, because one with other characters in it could lead to another file.
pub(crate) fn utf8_path(path: &Path) -> Result<String, Error> {
    let text = path.to_str().ok_or_else(|| Error::NotUtf8(path.into()))?;
    Ok(text.to_owned())
}

/// What a script has passed, for an error: only the start if it is long, so that the error takes no memory to speak of.
pub(crate) fn shown(text: &[u8]) -> String {
    const MAX_SIZE: usize = 256;

    let start = &text[..text.len().min(MAX_SIZE)];
    let dots = if start.len() < text.len() { "..." } else { "" };
    String::from_utf8_lossy(start).into_owned() + dots
}
