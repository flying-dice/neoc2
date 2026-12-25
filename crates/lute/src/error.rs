use std::{
    fmt, io,
    path::{Path, PathBuf},
};

/// Why the system did not do what a script asked for, or did not say what it wanted to know.
#[derive(Debug)]
pub enum Error {
    Closed,
    CannotOpen,
    CannotSeal,
    CurrentDirectory(io::Error),
    EndOfInput,
    ExecutablePath(io::Error),
    Input(io::Error),
    NoHomeDirectory,
    NotUtf8(PathBuf),
    PasswordHash(argon2::password_hash::Error),
    Random(getrandom::Error),
    Output(io::Error),
    /// What failed, at which path, and why.
    Path {
        action: &'static str,
        path: PathBuf,
        error: io::Error,
    },
    Reading(io::Error),
    Spawning(io::Error),
    /// What the system does not say about itself, and why.
    Unknown {
        what: &'static str,
        error: sysinfo::Error,
    },
    /// No processor of this number, or a system that says nothing about them.
    UnknownProcessor,
    UnknownHash(String),
    UnknownMode(String),
    UnknownOutput(String),
    /// What has another length than this number of bytes.
    WrongLength(&'static str, usize),
    VariableName(String),
    VariableValue(String),
    Writing(io::Error),
}

impl Error {
    /// A script gets the code of the error from it.
    pub fn kind(&self) -> io::ErrorKind {
        match self {
            Self::CurrentDirectory(error)
            | Self::ExecutablePath(error)
            | Self::Path { error, .. }
            | Self::Input(error)
            | Self::Output(error)
            | Self::Reading(error)
            | Self::Spawning(error)
            | Self::Writing(error) => error.kind(),
            Self::EndOfInput => io::ErrorKind::UnexpectedEof,
            Self::NoHomeDirectory => io::ErrorKind::NotFound,
            Self::NotUtf8(_) => io::ErrorKind::InvalidFilename,
            Self::CannotOpen => io::ErrorKind::InvalidData,
            Self::CannotSeal | Self::PasswordHash(_) | Self::Random(_) => io::ErrorKind::Other,
            Self::Closed
            | Self::UnknownHash(_)
            | Self::WrongLength(..)
            | Self::UnknownMode(_)
            | Self::UnknownOutput(_)
            | Self::VariableName(_)
            | Self::VariableValue(_) => io::ErrorKind::InvalidInput,
            Self::Unknown { .. } | Self::UnknownProcessor => io::ErrorKind::Unsupported,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::CannotOpen => f.write_str("failed to verify the message"),
            Self::CannotSeal => f.write_str("the message is too long"),
            Self::Closed => f.write_str("File handle is closed"),
            Self::CurrentDirectory(error) => {
                write!(f, "failed to get current working directory: {error}")
            }
            Self::EndOfInput => f.write_str("end of file"),
            Self::ExecutablePath(error) => write!(f, "failed to get executable path: {error}"),
            Self::Input(error) => write!(f, "Error reading input: {error}"),
            Self::NoHomeDirectory => f.write_str("failed to get home directory"),
            Self::NotUtf8(path) => write!(f, "not UTF-8: {}", path.display()),
            Self::Output(error) => write!(f, "Error writing output: {error}"),
            Self::Path {
                action,
                path,
                error,
            } => write!(f, "{action} {}: {error}", path.display()),
            Self::Reading(error) => write!(f, "Error reading file: {error}"),
            Self::Spawning(error) => write!(f, "Failed to spawn process: {error}"),
            Self::Unknown { what, error } => write!(f, "the system does not say {what}: {error}"),
            Self::UnknownProcessor => f.write_str("the system says nothing about this processor"),
            Self::PasswordHash(error) => write!(f, "failed to hash the password: {error}"),
            Self::Random(error) => write!(f, "the system has no random bytes: {error}"),
            Self::UnknownHash(name) => write!(f, "unknown hash function: {name}"),
            Self::WrongLength(what, expected) => write!(f, "{what} should be {expected} bytes"),
            Self::UnknownMode(mode) => write!(f, "Error decoding mode: {mode}"),
            Self::UnknownOutput(kind) => write!(f, "Invalid stdio kind: {kind}"),
            Self::VariableName(name) => {
                write!(f, "not a name of an environment variable: {name:?}")
            }
            Self::VariableValue(name) => {
                write!(f, "the environment variable {name} cannot hold a zero byte")
            }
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
