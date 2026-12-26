use std::{
    fmt, io,
    path::{Path, PathBuf},
};

use crate::crypto::{PASSWORD_MEMORY_KIB, PASSWORD_ROUNDS};

/// Why a function of this crate failed: the system refused it, or a script passed what it cannot use.
#[derive(Debug)]
pub enum Error {
    /// For [`crypto::open`](crate::crypto::open).
    CannotOpenBox,
    /// For [`crypto::seal`](crate::crypto::seal).
    CannotSealBox,
    Closed,
    CurrentDirectory(io::Error),
    EndOfInput,
    ExecutablePath(io::Error),
    ExpensivePasswordHash,
    HandlesExhausted,
    NoHomeDirectory,
    NotEnoughMemory,
    NotUtf8(PathBuf),
    PasswordHash(argon2::password_hash::Error),
    /// What failed, at which path, and why.
    Path {
        action: &'static str,
        path: PathBuf,
        error: io::Error,
    },
    /// The same for something that leads to `path` and is made at `other`.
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
    /// A program would get more in its paths, arguments and variables than any system allows.
    TooLongCommand,
    /// The variables that a script has changed would take too much memory.
    VariablesTooLarge,
    UnknownHash(String),
    UnknownMode(String),
    UnknownStdio(String),
    VariableName(String),
    VariableValue(String),
    VariableWithoutValue(String),
    Waiting(io::Error),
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
            | Self::Stdin(error)
            | Self::Stdout(error)
            | Self::Path { error, .. }
            | Self::Paths { error, .. }
            | Self::Reading(error)
            | Self::ProgramOutput(error)
            | Self::Spawning(error)
            | Self::Waiting(error)
            | Self::Writing(error) => error.kind(),
            Self::CannotOpenBox => io::ErrorKind::InvalidData,
            Self::CannotSealBox
            | Self::ExpensivePasswordHash
            | Self::PasswordHash(_)
            | Self::Random(_) => io::ErrorKind::Other,
            Self::EndOfInput => io::ErrorKind::UnexpectedEof,
            Self::HandlesExhausted | Self::VariablesTooLarge => io::ErrorKind::QuotaExceeded,
            Self::NoHomeDirectory => io::ErrorKind::NotFound,
            Self::NotEnoughMemory => io::ErrorKind::OutOfMemory,
            Self::NotUtf8(_) => io::ErrorKind::InvalidFilename,
            Self::SystemInformation { .. } => io::ErrorKind::Unsupported,
            Self::TooLongCommand => io::ErrorKind::ArgumentListTooLong,
            Self::Closed
            | Self::UnknownHash(_)
            | Self::UnknownMode(_)
            | Self::UnknownStdio(_)
            | Self::VariableName(_)
            | Self::VariableValue(_)
            | Self::VariableWithoutValue(_)
            | Self::WrongLength { .. } => io::ErrorKind::InvalidInput,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::CannotOpenBox => f.write_str("open: failed to verify the message"),
            Self::CannotSealBox => f.write_str("the message is too long"),
            Self::Closed => f.write_str("File handle is closed"),
            Self::CurrentDirectory(error) => {
                write!(
                    f,
                    "failed to get current working directory: {}",
                    in_words_of_lute(error)
                )
            }
            Self::EndOfInput => f.write_str("end of file"),
            Self::ExecutablePath(error) => {
                write!(
                    f,
                    "failed to get executable path: {}",
                    in_words_of_lute(error)
                )
            }
            Self::ExpensivePasswordHash => write!(
                f,
                "the password hash needs more than {} MiB of memory, or more work than {PASSWORD_ROUNDS} rounds with that much",
                PASSWORD_MEMORY_KIB >> 10
            ),
            Self::HandlesExhausted => f.write_str(
                "This program has no number left for another file, even after closing some",
            ),
            Self::NoHomeDirectory => f.write_str("failed to get home directory"),
            Self::NotEnoughMemory => f.write_str("not enough memory"),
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
            Self::Spawning(error) => {
                write!(f, "Failed to spawn process: {}", in_words_of_lute(error))
            }
            Self::Stdin(error) => write!(f, "Error reading input: {error}"),
            Self::Stdout(error) => write!(f, "Error writing output: {error}"),
            Self::SystemInformation { what, error } => {
                write!(f, "the system does not say {what}: {error}")
            }
            Self::VariablesTooLarge => {
                f.write_str("the changed environment variables are too long together")
            }
            Self::TooLongCommand => f.write_str(
                "the paths, arguments and variables of the program are too long together",
            ),
            Self::UnknownHash(name) => write!(f, "unknown hash function: {name}"),
            Self::UnknownMode(mode) => write!(f, "Error decoding mode: {mode}"),
            Self::UnknownStdio(kind) => write!(f, "Invalid stdio kind: {kind}"),
            Self::VariableName(_) => {
                f.write_str("Failed to set environment variable: invalid argument")
            }
            Self::VariableValue(name) => {
                write!(f, "the environment variable {name} cannot hold a zero byte")
            }
            Self::VariableWithoutValue(name) => {
                write!(f, "the environment variable {name} has no value")
            }
            Self::Waiting(error) => write!(f, "Failed to wait for the process: {error}"),
            Self::Writing(error) => write!(f, "Error writing file: {error}"),
            Self::WrongLength { what, expected } => {
                // Also for a key of `seal`, as in Lute.
                write!(f, "open: {what} buffer should be {expected} bytes")
            }
        }
    }
}

impl std::error::Error for Error {}

/// What the system says, as Lute's libuv writes it: with a small letter in front, and no number behind.
fn in_words_of_lute(error: &io::Error) -> String {
    let text = error.to_string();
    let words = text.split(" (os error").next().unwrap_or_default();
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_ascii_lowercase());
    first.into_iter().chain(letters).collect()
}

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
