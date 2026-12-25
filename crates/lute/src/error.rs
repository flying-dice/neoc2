use std::{
    fmt, io,
    path::{Path, PathBuf},
};

use crate::crypto::{PASSWORD_MEMORY_KIB, PASSWORD_ROUNDS};

/// Why a function of this crate failed: the system refused it, or a script passed what it cannot use.
#[derive(Debug)]
pub enum Error {
    CannotOpen,
    CannotSeal,
    Closed,
    /// There is no such server or socket, or its last event is over.
    Disconnected,
    CurrentDirectory(io::Error),
    EndOfInput,
    ExecutablePath(io::Error),
    ExpensivePasswordHash,
    HandlesExhausted,
    /// No server can start at this port.
    Listening(u16, io::Error),
    Network {
        action: &'static str,
        error: io::Error,
    },
    NoHomeDirectory,
    NotUtf8(PathBuf),
    PasswordHash(argon2::password_hash::Error),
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
        other: PathBuf,
        error: io::Error,
    },
    /// What a program wrote cannot be read, or is longer than a text can be.
    ProgramOutput(io::Error),
    Random(getrandom::Error),
    Reading(io::Error),
    Spawning(io::Error),
    Stdin(io::Error),
    Stdout(io::Error),
    /// What the system does not say about itself, and why.
    SystemInformation {
        what: &'static str,
        error: sysinfo::Error,
    },
    TextNotUtf8,
    /// A program would get more in its arguments and variables than any system allows.
    TooLongCommand,
    /// The variables that a script has changed would take too much memory.
    TooManyVariables,
    UnknownHash(String),
    UnknownMode(String),
    /// It is no status of an answer in HTTP.
    UnknownStatus,
    UnknownStdio(String),
    VariableName(String),
    VariableValue(String),
    VariableWithoutValue(String),
    Waiting(io::Error),
    Watching {
        path: PathBuf,
        error: notify::Error,
    },
    Writing(io::Error),
    /// What has another length than this number of bytes.
    WrongLength(&'static str, usize),
}

impl Error {
    /// A script gets the code of the error from it.
    pub fn kind(&self) -> io::ErrorKind {
        match self {
            Self::CurrentDirectory(error)
            | Self::ExecutablePath(error)
            | Self::Stdin(error)
            | Self::Listening(_, error)
            | Self::Network { error, .. }
            | Self::Stdout(error)
            | Self::Path { error, .. }
            | Self::Paths { error, .. }
            | Self::Reading(error)
            | Self::ProgramOutput(error)
            | Self::Spawning(error)
            | Self::Waiting(error)
            | Self::Writing(error) => error.kind(),
            Self::CannotOpen | Self::TextNotUtf8 => io::ErrorKind::InvalidData,
            Self::Disconnected => io::ErrorKind::NotConnected,
            Self::Watching { error, .. } => match &error.kind {
                notify::ErrorKind::Io(error) => error.kind(),
                notify::ErrorKind::PathNotFound => io::ErrorKind::NotFound,
                _ => io::ErrorKind::Other,
            },
            Self::CannotSeal
            | Self::ExpensivePasswordHash
            | Self::PasswordHash(_)
            | Self::Random(_) => io::ErrorKind::Other,
            Self::EndOfInput => io::ErrorKind::UnexpectedEof,
            Self::HandlesExhausted | Self::TooManyVariables => io::ErrorKind::QuotaExceeded,
            Self::NoHomeDirectory => io::ErrorKind::NotFound,
            Self::NotUtf8(_) => io::ErrorKind::InvalidFilename,
            Self::SystemInformation { .. } => io::ErrorKind::Unsupported,
            Self::TooLongCommand => io::ErrorKind::ArgumentListTooLong,
            Self::Closed
            | Self::UnknownHash(_)
            | Self::UnknownMode(_)
            | Self::UnknownStatus
            | Self::UnknownStdio(_)
            | Self::VariableName(_)
            | Self::VariableValue(_)
            | Self::VariableWithoutValue(_)
            | Self::WrongLength(..) => io::ErrorKind::InvalidInput,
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
            Self::Disconnected => f.write_str("Invalid or closed server or websocket"),
            Self::EndOfInput => f.write_str("end of file"),
            Self::ExecutablePath(error) => write!(f, "failed to get executable path: {error}"),
            Self::ExpensivePasswordHash => write!(
                f,
                "the password hash needs more than {} MiB of memory, or more work than {PASSWORD_ROUNDS} rounds with that much",
                PASSWORD_MEMORY_KIB >> 10
            ),
            Self::HandlesExhausted => f.write_str(
                "This program has no number left for another file or connection, even after closing some",
            ),
            Self::Listening(port, error) => write!(
                f,
                "failed to listen on port {port}, is it already in use? consider the reuseport option: {error}"
            ),
            Self::Network { action, error } => write!(f, "{action}: {error}"),
            Self::NoHomeDirectory => f.write_str("failed to get home directory"),
            Self::NotUtf8(path) => write!(f, "not UTF-8: {}", path.display()),
            Self::PasswordHash(error) => write!(f, "failed to hash the password: {error}"),
            Self::Path {
                action,
                path,
                error,
            } => write!(f, "{action} {}: {error}", path.display()),
            Self::Paths {
                action,
                path,
                other,
                error,
            } => write!(
                f,
                "{action} {} at {}: {error}",
                path.display(),
                other.display()
            ),
            Self::ProgramOutput(error) => {
                write!(f, "Failed to read what the process wrote: {error}")
            }
            Self::Random(error) => write!(f, "the system has no random bytes: {error}"),
            Self::Reading(error) => write!(f, "Error reading file: {error}"),
            Self::Spawning(error) => write!(f, "Failed to spawn process: {error}"),
            Self::Stdin(error) => write!(f, "Error reading input: {error}"),
            Self::Stdout(error) => write!(f, "Error writing output: {error}"),
            Self::SystemInformation { what, error } => {
                write!(f, "the system does not say {what}: {error}")
            }
            Self::TextNotUtf8 => f.write_str("a text for a websocket must be UTF-8"),
            Self::TooManyVariables => {
                f.write_str("the changed environment variables are too long together")
            }
            Self::TooLongCommand => {
                f.write_str("the arguments and variables of the program are too long")
            }
            Self::UnknownHash(name) => write!(f, "unknown hash function: {name}"),
            Self::UnknownMode(mode) => write!(f, "Error decoding mode: {mode}"),
            Self::UnknownStatus => f.write_str("the status of an answer is a number from 200 to 999"),
            Self::UnknownStdio(kind) => write!(f, "Invalid stdio kind: {kind}"),
            Self::VariableName(name) => {
                write!(f, "not a name of an environment variable: {name:?}")
            }
            Self::VariableValue(name) => {
                write!(f, "the environment variable {name} cannot hold a zero byte")
            }
            Self::VariableWithoutValue(name) => {
                write!(f, "the environment variable {name} has no value")
            }
            Self::Waiting(error) => write!(f, "Failed to wait for the process: {error}"),
            Self::Watching { path, error } => {
                write!(f, "Error watching {}: {error}", path.display())
            }
            Self::Writing(error) => write!(f, "Error writing file: {error}"),
            Self::WrongLength(what, expected) => write!(f, "{what} should be {expected} bytes"),
        }
    }
}

impl std::error::Error for Error {}

/// Refuses any other path, because one with other characters in it could lead to another file.
pub(crate) fn utf8_path(path: &Path) -> Result<String, Error> {
    let text = path.to_str().ok_or_else(|| Error::NotUtf8(path.into()))?;
    Ok(text.to_owned())
}
