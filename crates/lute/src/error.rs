use std::{fmt, io, path::PathBuf};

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
    EndOfInput,
    ExecutablePath(io::Error),
    HandlesExhausted,
    NoHomeDirectory,
    NotEnoughMemory,
    /// Windows cannot have it in a path.
    NotUtf8(String),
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
    /// The path of the folder for temporary files.
    TemporaryDirectory(io::Error),
    /// A program would get more in its paths, arguments and variables than any system allows.
    TooLongCommand,
    /// The variables that a script has changed would take too much memory.
    VariablesTooLarge,
    UnknownHash(String),
    UnknownMode(String),
    UnknownStdio(String),
    /// None can have this name.
    UnknownVariable(String),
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
            | Self::TemporaryDirectory(error)
            | Self::Waiting(error)
            | Self::Writing(error) => error.kind(),
            Self::CannotOpenBox => io::ErrorKind::InvalidData,
            Self::CannotSealBox | Self::Random(_) => io::ErrorKind::Other,
            Self::EndOfInput => io::ErrorKind::UnexpectedEof,
            Self::HandlesExhausted | Self::VariablesTooLarge => io::ErrorKind::QuotaExceeded,
            Self::NoHomeDirectory => io::ErrorKind::NotFound,
            Self::CannotHashPassword | Self::NotEnoughMemory => io::ErrorKind::OutOfMemory,
            Self::NotUtf8(_) => io::ErrorKind::InvalidFilename,
            Self::TooLongCommand => io::ErrorKind::ArgumentListTooLong,
            Self::Closed
            | Self::UnknownHash(_)
            | Self::UnknownMode(_)
            | Self::UnknownStdio(_)
            | Self::UnknownVariable(_)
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
            // Lute says so whatever the reason is.
            Self::CannotHashPassword => f.write_str("hash: hit memory limit for password hashing"),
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
                    "Failed to get executable path: {}",
                    in_words_of_lute(error)
                )
            }
            Self::HandlesExhausted => f.write_str(
                "This program has no number left for another file, even after closing some",
            ),
            Self::NoHomeDirectory => {
                f.write_str("failed to get home directory: no such file or directory")
            }
            Self::NotEnoughMemory => f.write_str("not enough memory"),
            Self::NotUtf8(path) => write!(f, "not UTF-8: {path}"),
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
            Self::TemporaryDirectory(error) => {
                write!(
                    f,
                    "failed to get temporary directory: {}",
                    in_words_of_lute(error)
                )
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
            Self::UnknownVariable(_) => {
                f.write_str("Failed to get environment variable: invalid argument")
            }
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
    if let Some(words) = words_of_lute_on_windows(error) {
        return words.to_owned();
    }
    let text = error.to_string();
    let words = text.split(" (os error").next().unwrap_or_default();
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_ascii_lowercase());
    first.into_iter().chain(letters).collect()
}

/// libuv has the words of Unix there too. These are for what happens when a program starts, by the numbers of `winerror.h`.
fn words_of_lute_on_windows(error: &io::Error) -> Option<&'static str> {
    if !cfg!(windows) {
        return None;
    }
    match error.raw_os_error() {
        // No file, no folder, or no name of a folder.
        Some(2 | 3 | 267) => Some("no such file or directory"),
        Some(5) => Some("operation not permitted"),
        Some(193) => Some("inappropriate file type or format"),
        Some(740) => Some("permission denied"),
        // Without words of Rust in it.
        None if error.get_ref().is_none() => match error.kind() {
            io::ErrorKind::InvalidInput => Some("invalid argument"),
            io::ErrorKind::NotFound => Some("no such file or directory"),
            _ => None,
        },
        _ => None,
    }
}

/// What a script has passed, for an error: only the start if it is long, so that the error takes no memory to speak of.
pub(crate) fn shown(text: &[u8]) -> String {
    const MAX_SIZE: usize = 256;

    let start = &text[..text.len().min(MAX_SIZE)];
    let dots = if start.len() < text.len() { "..." } else { "" };
    String::from_utf8_lossy(start).into_owned() + dots
}
